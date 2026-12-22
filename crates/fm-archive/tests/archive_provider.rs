//! Public archive-provider behavior for task 0076.

use std::{io::Write, sync::Arc};

use fm_archive::{ArchiveFileSystemProvider, ArchiveLimits};
use fm_domain::{EntryKind, Location};
use fm_vfs::{FileSystemProvider, ListOptions, ProviderCapabilities, ProviderRegistry, VfsError};
use rars::EntrySource;
use rars::rar50::{ArchiveEntry, Rar50Writer, WriterOptions};
use tempfile::tempdir;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use zip::{ZipWriter, write::SimpleFileOptions};

fn zip_location(path: &std::path::Path) -> Location {
    let file = Location::from_native_path(path).expect("temporary path is absolute");
    Location::parse(&format!("archive://{}!", &file.uri["file://".len()..]))
        .expect("archive URI is valid")
}

#[test]
fn registry_delegates_archive_uri_validation_to_the_archive_provider() {
    let root = tempdir().expect("temporary root");
    let location = zip_location(&root.path().join("example.zip"));
    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(ArchiveFileSystemProvider::new()));

    assert_eq!(
        registry
            .parse(&location.uri)
            .expect("valid archive location"),
        location
    );
    assert!(matches!(
        registry.parse(&format!("{}/../escape", location.uri)),
        Err(VfsError::InvalidLocation { .. })
    ));
}

/// Builds an uncompressed RAR 5 archive holding `entries` (name, bytes), with fixed metadata.
fn stored_rar(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
    entries
        .iter()
        .fold(
            Rar50Writer::new(WriterOptions::default()),
            |writer, (name, data)| {
                writer.entry(
                    ArchiveEntry::new(*name, EntrySource::from_bytes(data.to_vec()))
                        .with_mtime(Some(0))
                        .with_attributes(0x20)
                        .with_host_os(3),
                )
            },
        )
        .finish()
        .expect("build RAR fixture")
}

#[tokio::test]
async fn zip_comic_aliases_are_detected_by_content_and_navigable() {
    let root = tempdir().expect("temporary root");
    for name in ["comic.cbz", "comic.cbr"] {
        let archive_path = root.path().join(name);
        let file = std::fs::File::create(&archive_path).expect("create comic fixture");
        let mut writer = ZipWriter::new(file);
        writer
            .start_file("001.jpg", SimpleFileOptions::default())
            .expect("start comic page");
        writer.write_all(b"image bytes").expect("write comic page");
        writer.finish().expect("finish comic fixture");

        let page = ArchiveFileSystemProvider::new()
            .list(
                &zip_location(&archive_path),
                ListOptions::default(),
                CancellationToken::new(),
            )
            .await
            .expect("list ZIP comic alias");
        assert_eq!(page.entries.len(), 1, "fixture {name}");
        assert_eq!(page.entries[0].name, "001.jpg", "fixture {name}");
    }
}

#[tokio::test]
async fn zip_comic_with_a_prepended_stub_is_detected_by_reader_fallback() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("comic.cbz");
    let mut bytes = b"comic launcher stub".to_vec();
    {
        let mut cursor = std::io::Cursor::new(&mut bytes);
        cursor.set_position(cursor.get_ref().len() as u64);
        let mut writer = ZipWriter::new(cursor);
        writer
            .start_file("001.jpg", SimpleFileOptions::default())
            .expect("start comic page");
        writer.write_all(b"image bytes").expect("write comic page");
        writer.finish().expect("finish comic fixture");
    }
    std::fs::write(&archive_path, bytes).expect("write comic fixture");

    let page = ArchiveFileSystemProvider::new()
        .list(
            &zip_location(&archive_path),
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list ZIP comic with prepended bytes");
    assert_eq!(page.entries[0].name, "001.jpg");
}

fn zstd_bytes(data: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
}

fn lz4_bytes(data: &[u8]) -> Vec<u8> {
    let mut encoder = lz4_flex::frame::FrameEncoder::new(Vec::new());
    encoder.write_all(data).expect("write lz4 fixture");
    encoder.finish().expect("finish lz4 fixture")
}

fn lzma_bytes(data: &[u8]) -> Vec<u8> {
    let options = xz2::stream::LzmaOptions::new_preset(6).expect("lzma preset");
    let stream = xz2::stream::Stream::new_lzma_encoder(&options).expect("lzma encoder");
    let mut encoder = xz2::write::XzEncoder::new_stream(Vec::new(), stream);
    encoder.write_all(data).expect("write lzma fixture");
    encoder.finish().expect("finish lzma fixture")
}

fn tar_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut bytes);
        let content = b"tar report";
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "docs/report.txt", content.as_slice())
            .expect("append tar entry");
        builder.finish().expect("finish tar fixture");
    }
    bytes
}

#[tokio::test]
async fn tar_family_is_detected_by_content_and_navigable_read_only() {
    let root = tempdir().expect("temporary root");
    let tar = tar_bytes();
    let mut fixtures: Vec<(&str, Vec<u8>)> = vec![("raw.bin", tar.clone())];

    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&tar).expect("write gzip fixture");
    fixtures.push(("gzip.bin", gzip.finish().expect("finish gzip fixture")));

    let mut bzip = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    bzip.write_all(&tar).expect("write bzip2 fixture");
    fixtures.push(("bzip.bin", bzip.finish().expect("finish bzip2 fixture")));

    let mut xz = xz2::write::XzEncoder::new(Vec::new(), 6);
    xz.write_all(&tar).expect("write xz fixture");
    fixtures.push(("xz.bin", xz.finish().expect("finish xz fixture")));

    fixtures.push(("zstd.bin", zstd_bytes(&tar)));
    fixtures.push(("lz4.bin", lz4_bytes(&tar)));
    fixtures.push(("lzma.tar.lzma", lzma_bytes(&tar)));

    let provider = ArchiveFileSystemProvider::new();
    for (name, bytes) in fixtures {
        let archive_path = root.path().join(name);
        std::fs::write(&archive_path, bytes).expect("write tar-family fixture");
        let docs = zip_location(&archive_path)
            .join("docs")
            .expect("safe child");
        let page = provider
            .list(&docs, ListOptions::default(), CancellationToken::new())
            .await
            .expect("list tar-family directory");
        assert_eq!(page.entries[0].name, "report.txt", "fixture {name}");
        assert_eq!(page.entries[0].size, Some(10), "fixture {name}");
        let capabilities = provider
            .capabilities_for(&docs)
            .expect("detect tar capabilities");
        assert!(capabilities.contains(fm_vfs::ProviderCapabilities::READ));
        assert!(!capabilities.contains(fm_vfs::ProviderCapabilities::WRITE));

        let mut reader = provider
            .open_read(
                &fm_vfs::EntryRef {
                    id: fm_domain::EntryId::new(),
                    location: docs.join("report.txt").expect("entry location"),
                },
                CancellationToken::new(),
            )
            .await
            .expect("read tar-family entry");
        let mut content = Vec::new();
        reader
            .read_to_end(&mut content)
            .await
            .expect("read content");
        assert_eq!(content, b"tar report", "fixture {name}");
    }
}

/// Task 0497: a single bzip2 or xz file is one entry named without its suffix, not a "tar".
#[tokio::test]
async fn standalone_bzip2_and_xz_files_are_single_entries() {
    use std::io::Write as _;
    let root = tempdir().expect("temporary root");
    let bzip2 = {
        let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
        encoder.write_all(b"notes text").expect("write");
        encoder.finish().expect("finish")
    };
    let xz = {
        let mut encoder = xz2::write::XzEncoder::new(Vec::new(), 6);
        encoder.write_all(b"sql dump").expect("write");
        encoder.finish().expect("finish")
    };
    let provider = ArchiveFileSystemProvider::new();
    for (file, bytes, name, expected) in [
        ("notes.txt.bz2", bzip2, "notes.txt", &b"notes text"[..]),
        ("dump.sql.xz", xz, "dump.sql", &b"sql dump"[..]),
        (
            "app.log.zst",
            zstd_bytes(b"log line"),
            "app.log",
            &b"log line"[..],
        ),
        (
            "app.log.lz4",
            lz4_bytes(b"log line"),
            "app.log",
            &b"log line"[..],
        ),
        (
            "app.log.lzma",
            lzma_bytes(b"log line"),
            "app.log",
            &b"log line"[..],
        ),
    ] {
        let archive_path = root.path().join(file);
        std::fs::write(&archive_path, bytes).expect("write fixture");
        let archive_root = zip_location(&archive_path);
        let page = provider
            .list(
                &archive_root,
                ListOptions::default(),
                CancellationToken::new(),
            )
            .await
            .expect("list single compressed file");
        assert_eq!(page.entries.len(), 1, "{file}");
        assert_eq!(page.entries[0].name, name);
        let mut reader = provider
            .open_read(
                &fm_vfs::EntryRef {
                    id: page.entries[0].id,
                    location: archive_root.join(name).expect("entry location"),
                },
                CancellationToken::new(),
            )
            .await
            .expect("open member");
        let mut content = Vec::new();
        reader.read_to_end(&mut content).await.expect("read");
        assert_eq!(content, expected, "{file}");
    }
}

#[tokio::test]
async fn standalone_gzip_is_exposed_as_a_single_read_only_file() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("chapter.txt.gz");
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(b"comic chapter")
        .expect("write gzip fixture");
    std::fs::write(&archive_path, gzip.finish().expect("finish gzip fixture"))
        .expect("write standalone gzip");
    let provider = ArchiveFileSystemProvider::new();
    let archive_root = zip_location(&archive_path);

    let page = provider
        .list(
            &archive_root,
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list standalone gzip");
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].name, "chapter.txt");
    assert_eq!(page.entries[0].kind, EntryKind::File);

    let mut reader = provider
        .open_read(
            &fm_vfs::EntryRef {
                id: page.entries[0].id,
                location: archive_root.join("chapter.txt").expect("entry location"),
            },
            CancellationToken::new(),
        )
        .await
        .expect("read gzip member");
    let mut content = Vec::new();
    reader
        .read_to_end(&mut content)
        .await
        .expect("read content");
    assert_eq!(content, b"comic chapter");
    assert!(
        !provider
            .capabilities_for(&archive_root)
            .expect("gzip capabilities")
            .contains(ProviderCapabilities::WRITE)
    );
}

#[tokio::test]
async fn rar_comic_is_navigable_and_read_only() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("comic.cbr");
    let bytes = stored_rar(&[(b"pages/001.jpg", b"image bytes")]);
    std::fs::write(&archive_path, bytes).expect("write RAR fixture");
    let provider = ArchiveFileSystemProvider::new();
    let location = zip_location(&archive_path);

    let capabilities = provider
        .capabilities_for(&location)
        .expect("detect RAR capabilities");
    assert!(capabilities.contains(ProviderCapabilities::LIST));
    assert!(capabilities.contains(ProviderCapabilities::READ));
    assert!(!capabilities.contains(ProviderCapabilities::WRITE));

    let pages = location.join("pages").expect("pages location");
    let page = provider
        .list(&pages, ListOptions::default(), CancellationToken::new())
        .await
        .expect("list RAR comic");
    assert_eq!(page.entries[0].name, "001.jpg");
    let mut reader = provider
        .open_read(
            &fm_vfs::EntryRef {
                id: page.entries[0].id,
                location: pages.join("001.jpg").expect("page location"),
            },
            CancellationToken::new(),
        )
        .await
        .expect("read RAR comic page");
    let mut content = Vec::new();
    reader.read_to_end(&mut content).await.expect("read page");
    assert_eq!(content, b"image bytes");
}

#[tokio::test]
async fn reading_a_rar_comic_page_does_not_extract_later_pages() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("comic.cbr");
    let mut bytes = stored_rar(&[
        (b"001.jpg", b"first image bytes"),
        (b"002.jpg", b"second image bytes"),
    ]);
    let trailing_page = bytes
        .windows(b"second image bytes".len())
        .position(|window| window == b"second image bytes")
        .expect("find trailing page payload");
    bytes[trailing_page] ^= 0xff;
    std::fs::write(&archive_path, bytes).expect("write RAR fixture");

    let provider = ArchiveFileSystemProvider::new();
    let mut reader = provider
        .open_read(
            &fm_vfs::EntryRef {
                id: fm_domain::EntryId::new(),
                location: zip_location(&archive_path)
                    .join("001.jpg")
                    .expect("page location"),
            },
            CancellationToken::new(),
        )
        .await
        .expect("read first page without decoding trailing page");
    let mut content = Vec::new();
    reader.read_to_end(&mut content).await.expect("read page");
    assert_eq!(content, b"first image bytes");
}

#[tokio::test]
async fn committing_a_staged_file_transactionally_adds_it_to_a_zip() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    ZipWriter::new(std::fs::File::create(&archive_path).expect("create fixture"))
        .finish()
        .expect("finish fixture");
    let provider = ArchiveFileSystemProvider::new();
    let archive_root = zip_location(&archive_path);
    let temporary = archive_root
        .join(".fm-copy-test")
        .expect("temporary location");
    let destination = archive_root
        .join("report.txt")
        .expect("destination location");
    let mut stream = provider
        .open_write(
            &temporary,
            fm_vfs::WriteOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("open staged write");
    stream
        .write_all(b"quarterly report")
        .await
        .expect("write staged content");
    stream.shutdown().await.expect("flush staged content");
    drop(stream);

    provider
        .commit_copy(
            &fm_vfs::EntryRef {
                id: fm_domain::EntryId::new(),
                location: destination.clone(),
            },
            &temporary,
            &destination,
            fm_vfs::CopyCommitOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("publish archive rewrite");

    let page = provider
        .list(
            &archive_root,
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list rewritten archive");
    assert_eq!(
        page.entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["report.txt"]
    );
}

#[tokio::test]
async fn zip_entry_can_be_streamed_through_the_provider_interface() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("report.txt", SimpleFileOptions::default())
        .expect("start fixture entry");
    writer
        .write_all(b"quarterly report")
        .expect("write fixture");
    writer.finish().expect("finish fixture");

    let location = zip_location(&archive_path)
        .join("report.txt")
        .expect("entry location");
    let mut reader = ArchiveFileSystemProvider::new()
        .open_read(
            &fm_vfs::EntryRef {
                id: fm_domain::EntryId::new(),
                location,
            },
            CancellationToken::new(),
        )
        .await
        .expect("open archive entry");
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .await
        .expect("read archive entry");

    assert_eq!(bytes, b"quarterly report");
}

#[tokio::test]
async fn metadata_reports_compressed_size_and_compression_method_for_a_zip_entry() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file(
            "report.txt",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )
        .expect("start fixture entry");
    // Compressible content, so the deflated size is meaningfully smaller than the source.
    let content = b"quarterly report ".repeat(64);
    writer.write_all(&content).expect("write fixture");
    writer.finish().expect("finish fixture");

    let location = zip_location(&archive_path)
        .join("report.txt")
        .expect("entry location");
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location,
    };
    let metadata = ArchiveFileSystemProvider::new()
        .metadata(&entry, CancellationToken::new())
        .await
        .expect("fetch archive entry metadata");

    let archive = metadata.archive.expect("archive metadata is populated");
    assert_eq!(archive.uncompressed_size, Some(content.len() as u64));
    let compressed_size = archive.compressed_size.expect("compressed size is known");
    assert!(compressed_size > 0 && compressed_size < content.len() as u64);
    assert_eq!(archive.compression_method.as_deref(), Some("Deflated"));
}

#[tokio::test]
async fn metadata_reports_no_archive_info_for_a_directory_entry() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .add_directory("photos/", SimpleFileOptions::default())
        .expect("start fixture directory");
    writer.finish().expect("finish fixture");

    let location = zip_location(&archive_path)
        .join("photos")
        .expect("entry location");
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location,
    };
    let metadata = ArchiveFileSystemProvider::new()
        .metadata(&entry, CancellationToken::new())
        .await
        .expect("fetch archive entry metadata");

    assert!(metadata.archive.is_none());
}

#[tokio::test]
async fn encrypted_zip_distinguishes_missing_wrong_and_cached_correct_passwords() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("encrypted.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file(
            "secret.txt",
            SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, "correct"),
        )
        .expect("start encrypted entry");
    writer.write_all(b"classified").expect("write fixture");
    writer.finish().expect("finish fixture");
    let provider = ArchiveFileSystemProvider::new();
    let root_location = zip_location(&archive_path);
    let entry_location = root_location.join("secret.txt").expect("entry location");
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: entry_location,
    };

    let missing = provider.open_read(&entry, CancellationToken::new()).await;
    assert!(matches!(missing, Err(VfsError::CredentialRequired)));

    provider
        .cache_password(&root_location, "wrong".to_owned())
        .expect("cache wrong password for this backend session");
    let wrong = provider.open_read(&entry, CancellationToken::new()).await;
    assert!(matches!(wrong, Err(VfsError::InvalidCredential)));

    provider
        .cache_password(&root_location, "correct".to_owned())
        .expect("replace cached password");
    let mut reader = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .expect("retry with cached correct password");
    let mut content = Vec::new();
    reader.read_to_end(&mut content).await.expect("read secret");
    assert_eq!(content, b"classified");
}

#[tokio::test]
async fn zip_archive_is_navigable_as_directories_without_extracting_it() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("docs/report.txt", SimpleFileOptions::default())
        .expect("start fixture entry");
    writer
        .write_all(b"quarterly report")
        .expect("write fixture");
    writer.finish().expect("finish fixture");

    let provider = ArchiveFileSystemProvider::new();
    let archive_root = zip_location(&archive_path);
    let root_page = provider
        .list(
            &archive_root,
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list archive root");
    assert_eq!(root_page.entries.len(), 1);
    assert_eq!(root_page.entries[0].name, "docs");
    assert_eq!(root_page.entries[0].kind, EntryKind::Directory);

    let docs_page = provider
        .list(
            &archive_root.join("docs").expect("safe child"),
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list virtual directory");
    assert_eq!(docs_page.entries.len(), 1);
    assert_eq!(docs_page.entries[0].name, "report.txt");
    assert_eq!(docs_page.entries[0].kind, EntryKind::File);
    assert_eq!(docs_page.entries[0].size, Some(16));
    assert!(docs_page.entries[0].modified_at.is_some());
}

#[tokio::test]
async fn zip_inner_paths_with_spaces_are_navigable() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("XIII Mysterie/cover.jpg", SimpleFileOptions::default())
        .expect("start fixture entry");
    writer.write_all(b"cover").expect("write fixture");
    writer.finish().expect("finish fixture");

    let provider = ArchiveFileSystemProvider::new();
    let archive_root = zip_location(&archive_path);
    let root_page = provider
        .list(
            &archive_root,
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list archive root");
    assert_eq!(root_page.entries.len(), 1);
    assert_eq!(root_page.entries[0].name, "XIII Mysterie");
    assert_eq!(root_page.entries[0].kind, EntryKind::Directory);

    let nested_page = provider
        .list(
            &archive_root.join("XIII Mysterie").expect("safe child"),
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list space-containing virtual directory");
    assert_eq!(nested_page.entries.len(), 1);
    assert_eq!(nested_page.entries[0].name, "cover.jpg");
    assert_eq!(nested_page.entries[0].kind, EntryKind::File);
}

#[tokio::test]
async fn seven_zip_archive_is_detected_by_content_and_navigable() {
    let root = tempdir().expect("temporary root");
    // Deliberately avoid a `.7z` suffix: provider format detection must inspect content.
    let archive_path = root.path().join("archive.bin");
    let mut writer = sevenz_rust2::ArchiveWriter::create(&archive_path).expect("create 7z fixture");
    writer
        .push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("docs/über.txt"),
            Some(b"seven zip".as_slice()),
        )
        .expect("write 7z fixture entry");
    writer.finish().expect("finish 7z fixture");

    let provider = ArchiveFileSystemProvider::new();
    let docs = zip_location(&archive_path)
        .join("docs")
        .expect("safe child");
    let page = provider
        .list(&docs, ListOptions::default(), CancellationToken::new())
        .await
        .expect("list 7z directory");

    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].name, "über.txt");
    assert_eq!(page.entries[0].size, Some(9));
    let capabilities = provider
        .capabilities_for(&docs)
        .expect("detect 7z capabilities");
    assert!(capabilities.contains(fm_vfs::ProviderCapabilities::READ));
    assert!(!capabilities.contains(fm_vfs::ProviderCapabilities::WRITE));
}

#[tokio::test]
async fn archive_summary_metadata_reuses_content_detection_for_zip_tar_and_seven_zip() {
    let root = tempdir().expect("temporary root");
    let zip_path = root.path().join("zip.bin");
    let zip_file = std::fs::File::create(&zip_path).expect("create zip fixture");
    let mut zip_writer = ZipWriter::new(zip_file);
    zip_writer
        .start_file(
            "report.txt",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )
        .expect("start zip entry");
    zip_writer
        .write_all(&vec![b'a'; 4_096])
        .expect("write zip entry");
    zip_writer.finish().expect("finish zip fixture");

    let tar_path = root.path().join("tar.bin");
    std::fs::write(&tar_path, tar_bytes()).expect("write tar fixture");

    let seven_path = root.path().join("seven.bin");
    let mut seven_writer =
        sevenz_rust2::ArchiveWriter::create(&seven_path).expect("create 7z fixture");
    seven_writer
        .push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("report.txt"),
            Some(vec![b'b'; 4_096].as_slice()),
        )
        .expect("write 7z entry");
    seven_writer.finish().expect("finish 7z fixture");

    let provider = ArchiveFileSystemProvider::new();
    let zip = provider
        .summary_metadata(&zip_location(&zip_path))
        .await
        .expect("summarize zip");
    let tar = provider
        .summary_metadata(&zip_location(&tar_path))
        .await
        .expect("summarize tar");
    let seven = provider
        .summary_metadata(&zip_location(&seven_path))
        .await
        .expect("summarize 7z");

    assert_eq!(zip.format, "zip");
    assert!(zip.compressed_size.is_some_and(|size| size < 4_096));
    assert_eq!(tar.format, "tar");
    assert_eq!(tar.compressed_size, None);
    assert_eq!(seven.format, "7z");
    assert!(seven.compressed_size.is_some_and(|size| size < 4_096));
}

#[tokio::test]
async fn deleting_a_non_empty_zip_directory_rewrites_the_archive_tree() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("delete.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("keep.txt", SimpleFileOptions::default())
        .expect("start keep entry");
    writer.write_all(b"keep").expect("write keep entry");
    writer
        .start_file("docs/one.txt", SimpleFileOptions::default())
        .expect("start first child");
    writer.write_all(b"one").expect("write first child");
    writer
        .start_file("docs/nested/two.txt", SimpleFileOptions::default())
        .expect("start nested child");
    writer.write_all(b"two").expect("write nested child");
    writer.finish().expect("finish fixture");
    let provider = ArchiveFileSystemProvider::new();
    let archive_root = zip_location(&archive_path);
    let docs = archive_root.join("docs").expect("directory location");

    provider
        .remove(
            &fm_vfs::EntryRef {
                id: fm_domain::EntryId::new(),
                location: docs,
            },
            fm_vfs::RemoveOptions {
                recursive: true,
                use_trash: false,
            },
            CancellationToken::new(),
        )
        .await
        .expect("delete archive tree");

    let page = provider
        .list(
            &archive_root,
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list rewritten archive");
    assert_eq!(
        page.entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        vec!["keep.txt"]
    );
}

#[tokio::test]
async fn opening_an_entry_over_the_uncompressed_limit_is_rejected_before_expansion() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("bomb.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("large.txt", SimpleFileOptions::default())
        .expect("start entry");
    writer.write_all(b"five!").expect("write entry");
    writer.finish().expect("finish fixture");
    let provider = ArchiveFileSystemProvider::with_limits(ArchiveLimits {
        max_uncompressed_entry_bytes: 4,
        max_expansion_ratio: 1_000,
    });
    let location = zip_location(&archive_path)
        .join("large.txt")
        .expect("entry location");

    let error = match provider
        .open_read(
            &fm_vfs::EntryRef {
                id: fm_domain::EntryId::new(),
                location,
            },
            CancellationToken::new(),
        )
        .await
    {
        Ok(_) => panic!("oversized expansion must be rejected"),
        Err(error) => error,
    };

    assert!(matches!(
        error,
        fm_vfs::VfsError::ArchiveResourceLimit {
            kind: "uncompressedEntryBytes"
        }
    ));
}

#[tokio::test]
async fn unsafe_archive_entry_paths_are_rejected_during_browsing() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("unsafe.zip");
    let file = std::fs::File::create(&archive_path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("../escape.txt", SimpleFileOptions::default())
        .expect("start unsafe entry");
    writer.write_all(b"escape").expect("write entry");
    writer.finish().expect("finish fixture");

    let error = ArchiveFileSystemProvider::new()
        .list(
            &zip_location(&archive_path),
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect_err("unsafe path must reject archive");

    assert!(matches!(error, fm_vfs::VfsError::UnsafeArchiveEntry));
}

#[tokio::test]
async fn corrupt_zip_returns_a_typed_error_without_extracting_or_panicking() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("corrupt.bin");
    std::fs::write(&archive_path, b"PK\x03\x04truncated").expect("write corrupt fixture");

    let result = ArchiveFileSystemProvider::new()
        .list(
            &zip_location(&archive_path),
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await;

    assert!(matches!(result, Err(VfsError::Io { .. })));
}

#[tokio::test]
async fn tar_link_entries_are_rejected_instead_of_being_followed() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("links.tar");
    let file = std::fs::File::create(&archive_path).expect("create tar fixture");
    let mut builder = tar::Builder::new(file);
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    header.set_mode(0o777);
    header
        .set_link_name("../../outside")
        .expect("set link target");
    header.set_cksum();
    builder
        .append_data(&mut header, "escape-link", std::io::empty())
        .expect("append symlink");
    builder.finish().expect("finish tar fixture");

    let result = ArchiveFileSystemProvider::new()
        .list(
            &zip_location(&archive_path),
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await;

    assert!(matches!(result, Err(VfsError::UnsafeArchiveEntry)));
}

async fn range_of(
    provider: &ArchiveFileSystemProvider,
    location: &Location,
    offset: u64,
    length: Option<u64>,
) -> Result<Vec<u8>, VfsError> {
    let mut reader = provider
        .read_range(
            &fm_vfs::EntryRef {
                id: fm_domain::EntryId::new(),
                location: location.clone(),
            },
            offset,
            length,
            CancellationToken::new(),
        )
        .await?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.expect("read range");
    Ok(bytes)
}

fn zip_with(path: &std::path::Path, method: zip::CompressionMethod, name: &str, content: &[u8]) {
    let file = std::fs::File::create(path).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file(
            name,
            SimpleFileOptions::default().compression_method(method),
        )
        .expect("start entry");
    writer.write_all(content).expect("write entry");
    writer.finish().expect("finish fixture");
}

#[tokio::test]
async fn archive_entries_support_byte_ranges_for_stored_and_compressed_zip_entries() {
    let root = tempdir().expect("temporary root");
    let content: Vec<u8> = (0..=255_u8).cycle().take(5_000).collect();
    let provider = ArchiveFileSystemProvider::new();
    assert!(
        provider
            .capabilities()
            .contains(ProviderCapabilities::RANDOM_ACCESS)
    );

    for (file_name, method) in [
        ("stored.zip", zip::CompressionMethod::Stored),
        ("deflated.zip", zip::CompressionMethod::Deflated),
    ] {
        let archive_path = root.path().join(file_name);
        zip_with(&archive_path, method, "track.mp3", &content);
        let location = zip_location(&archive_path)
            .join("track.mp3")
            .expect("entry location");

        assert_eq!(
            range_of(&provider, &location, 1_000, Some(10))
                .await
                .expect("middle"),
            content[1_000..1_010],
            "{file_name}"
        );
        assert_eq!(
            range_of(&provider, &location, 4_990, None)
                .await
                .expect("tail"),
            content[4_990..],
            "{file_name}"
        );
        assert!(
            range_of(&provider, &location, 6_000, Some(10))
                .await
                .expect("past end")
                .is_empty(),
            "{file_name}"
        );
        // A repeated range is served from the same seekable copy.
        assert_eq!(
            range_of(&provider, &location, 0, Some(3))
                .await
                .expect("head"),
            content[..3],
            "{file_name}"
        );
    }
}

#[tokio::test]
async fn ranges_of_tar_entries_and_encrypted_zip_entries_follow_the_normal_rules() {
    let root = tempdir().expect("temporary root");
    let provider = ArchiveFileSystemProvider::new();

    let tar_path = root.path().join("sample.tar");
    std::fs::write(&tar_path, tar_bytes()).expect("tar fixture");
    let tar_entry = zip_location(&tar_path)
        .join("docs")
        .and_then(|docs| docs.join("report.txt"))
        .expect("tar entry");
    assert_eq!(
        range_of(&provider, &tar_entry, 4, Some(6))
            .await
            .expect("tar range"),
        b"report"
    );
    assert_eq!(
        range_of(&provider, &tar_entry, 4, Some(6))
            .await
            .expect("cached tar range"),
        b"report"
    );

    let encrypted = root.path().join("encrypted.zip");
    let file = std::fs::File::create(&encrypted).expect("create fixture");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file(
            "secret.mp3",
            SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, "correct"),
        )
        .expect("start encrypted entry");
    writer.write_all(b"classified bytes").expect("write");
    writer.finish().expect("finish");
    let archive_root = zip_location(&encrypted);
    let entry = archive_root.join("secret.mp3").expect("entry");
    assert!(matches!(
        range_of(&provider, &entry, 0, Some(4)).await,
        Err(VfsError::CredentialRequired)
    ));
    provider
        .cache_password(&archive_root, "correct".to_owned())
        .expect("cache password");
    assert_eq!(
        range_of(&provider, &entry, 11, Some(5))
            .await
            .expect("decrypted range"),
        b"bytes"
    );
}

#[tokio::test]
async fn inspecting_a_zip_root_reports_a_writable_directory() {
    let root = tempdir().expect("temporary root");
    let archive_path = root.path().join("sample.zip");
    let file = std::fs::File::create(&archive_path).expect("create ZIP");
    let mut writer = ZipWriter::new(file);
    writer
        .start_file("a.txt", SimpleFileOptions::default())
        .expect("start entry");
    writer.write_all(b"a").expect("write entry");
    writer.finish().expect("finish ZIP");

    let location = zip_location(&archive_path);
    let entry = ArchiveFileSystemProvider::new()
        .inspect(
            &fm_vfs::EntryRef {
                id: fm_domain::EntryId::new(),
                location,
            },
            CancellationToken::new(),
        )
        .await
        .expect("inspect archive root");

    assert_eq!(entry.kind, EntryKind::Directory);
    assert!(!entry.read_only, "a ZIP root must accept drops");
}

/// `outer.zip` holds `docs/inner.zip`, which holds `notes/readme.txt`.
fn nested_zip_fixture(root: &std::path::Path) -> std::path::PathBuf {
    nested_zip_fixture_with(root, zip::CompressionMethod::Deflated)
}

fn nested_zip_fixture_with(
    root: &std::path::Path,
    method: zip::CompressionMethod,
) -> std::path::PathBuf {
    let mut inner = Vec::new();
    {
        let mut writer = ZipWriter::new(std::io::Cursor::new(&mut inner));
        writer
            .start_file("notes/readme.txt", SimpleFileOptions::default())
            .expect("start inner entry");
        writer
            .write_all(b"nested hello")
            .expect("write inner entry");
        writer.finish().expect("finish inner zip");
    }
    let outer_path = root.join("outer.zip");
    let mut writer = ZipWriter::new(std::fs::File::create(&outer_path).expect("create outer"));
    writer
        .start_file(
            "docs/inner.zip",
            SimpleFileOptions::default().compression_method(method),
        )
        .expect("start outer entry");
    writer.write_all(&inner).expect("write outer entry");
    writer.finish().expect("finish outer zip");
    outer_path
}

#[tokio::test]
async fn archive_inside_an_archive_is_navigable_and_readable() {
    let root = tempdir().expect("temporary root");
    let outer = zip_location(&nested_zip_fixture(root.path()));
    let provider = ArchiveFileSystemProvider::new();

    let nested_root = outer
        .join("docs")
        .expect("nested archive fixture")
        .join("inner.zip")
        .expect("nested archive fixture");
    let nested_root = Location::parse(&format!("{}!", nested_root.uri)).expect("nested URI parses");
    assert_eq!(
        nested_root.name().expect("nested archive fixture"),
        "inner.zip"
    );
    assert_eq!(
        nested_root
            .parent()
            .expect("nested archive fixture")
            .expect("nested archive fixture")
            .uri,
        outer.join("docs").expect("nested archive fixture").uri
    );

    let page = provider
        .list(
            &nested_root,
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list nested archive");
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].name, "notes");
    assert!(
        !page.entries[0].read_only,
        "a ZIP nested one level deep is editable"
    );

    let file = nested_root
        .join("notes")
        .expect("nested archive fixture")
        .join("readme.txt")
        .expect("nested archive fixture");
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: file.clone(),
    };
    let mut stream = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .expect("open nested entry");
    let mut text = String::new();
    stream
        .read_to_string(&mut text)
        .await
        .expect("read nested entry");
    assert_eq!(text, "nested hello");
}

#[tokio::test]
async fn stored_archive_inside_an_archive_is_read_in_place_including_ranges() {
    let root = tempdir().expect("temporary root");
    let outer = zip_location(&nested_zip_fixture_with(
        root.path(),
        zip::CompressionMethod::Stored,
    ));
    let provider = ArchiveFileSystemProvider::new();
    let nested_root = Location::parse(&format!(
        "{}!",
        outer
            .join("docs")
            .expect("nested archive fixture")
            .join("inner.zip")
            .expect("nested archive fixture")
            .uri
    ))
    .expect("nested archive fixture");

    let page = provider
        .list(
            &nested_root.join("notes").expect("nested archive fixture"),
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("list stored nested archive");
    assert_eq!(page.entries[0].name, "readme.txt");

    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: nested_root
            .join("notes")
            .expect("nested archive fixture")
            .join("readme.txt")
            .expect("nested archive fixture"),
    };
    let mut stream = provider
        .read_range(&entry, 7, Some(5), CancellationToken::new())
        .await
        .expect("range read");
    let mut text = String::new();
    stream
        .read_to_string(&mut text)
        .await
        .expect("nested archive fixture");
    assert_eq!(text, "hello");
}

fn nested_root(outer: &Location) -> Location {
    Location::parse(&format!(
        "{}!",
        outer
            .join("docs")
            .expect("nested archive fixture")
            .join("inner.zip")
            .expect("nested archive fixture")
            .uri
    ))
    .expect("nested archive fixture")
}

async fn nested_names(provider: &ArchiveFileSystemProvider, root: &Location) -> Vec<String> {
    provider
        .list(root, ListOptions::default(), CancellationToken::new())
        .await
        .expect("list nested archive")
        .entries
        .into_iter()
        .map(|entry| entry.name)
        .collect()
}

#[tokio::test]
async fn nested_archive_edits_stay_pending_until_committed_into_the_outer_archive() {
    let root = tempdir().expect("temporary root");
    let outer_path = nested_zip_fixture(root.path());
    let outer = zip_location(&outer_path);
    let nested = nested_root(&outer);
    let provider = ArchiveFileSystemProvider::new();
    let before = std::fs::read(&outer_path).expect("nested archive fixture");

    provider
        .create_directory(&nested, "added", CancellationToken::new())
        .await
        .expect("create a directory inside the nested archive");

    // Edits show up immediately, but the outer archive is untouched and the edit is pending.
    assert_eq!(nested_names(&provider, &nested).await, ["added", "notes"]);
    assert_eq!(
        std::fs::read(&outer_path).expect("nested archive fixture"),
        before
    );
    let pending = provider.pending_edits();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].root, nested);
    assert_eq!(pending[0].name, "inner.zip");

    provider.commit_edit(&nested).await.expect("write back");
    assert!(provider.pending_edits().is_empty());
    assert_ne!(
        std::fs::read(&outer_path).expect("nested archive fixture"),
        before
    );
    // A fresh provider (nothing cached) sees the committed change through the outer archive.
    assert_eq!(
        nested_names(&ArchiveFileSystemProvider::new(), &nested).await,
        ["added", "notes"]
    );
}

#[tokio::test]
async fn discarding_nested_archive_edits_leaves_the_outer_archive_unchanged() {
    let root = tempdir().expect("temporary root");
    let outer_path = nested_zip_fixture(root.path());
    let nested = nested_root(&zip_location(&outer_path));
    let provider = ArchiveFileSystemProvider::new();
    let before = std::fs::read(&outer_path).expect("nested archive fixture");

    provider
        .create_directory(&nested, "added", CancellationToken::new())
        .await
        .expect("nested archive fixture");
    provider.discard_edit(&nested);

    assert!(provider.pending_edits().is_empty());
    assert_eq!(nested_names(&provider, &nested).await, ["notes"]);
    assert_eq!(
        std::fs::read(&outer_path).expect("nested archive fixture"),
        before
    );
}

#[tokio::test]
async fn committing_refuses_to_overwrite_an_outer_archive_that_changed() {
    let root = tempdir().expect("temporary root");
    let outer_path = nested_zip_fixture(root.path());
    let nested = nested_root(&zip_location(&outer_path));
    let provider = ArchiveFileSystemProvider::new();
    provider
        .create_directory(&nested, "added", CancellationToken::new())
        .await
        .expect("nested archive fixture");

    // Something else rewrites the outer archive meanwhile.
    let mut bytes = std::fs::read(&outer_path).expect("nested archive fixture");
    bytes.extend_from_slice(b"trailing");
    std::fs::write(&outer_path, &bytes).expect("nested archive fixture");

    assert!(provider.commit_edit(&nested).await.is_err());
    assert_eq!(
        std::fs::read(&outer_path).expect("nested archive fixture"),
        bytes
    );
    assert_eq!(provider.pending_edits().len(), 1, "the edit is kept");
}

#[tokio::test]
async fn archives_nested_two_levels_deep_stay_read_only() {
    let root = tempdir().expect("temporary root");
    let mut innermost = Vec::new();
    {
        let mut writer = ZipWriter::new(std::io::Cursor::new(&mut innermost));
        writer
            .start_file("a.txt", SimpleFileOptions::default())
            .expect("nested archive fixture");
        writer.write_all(b"a").expect("nested archive fixture");
        writer.finish().expect("nested archive fixture");
    }
    let mut middle = Vec::new();
    {
        let mut writer = ZipWriter::new(std::io::Cursor::new(&mut middle));
        writer
            .start_file("deep.zip", SimpleFileOptions::default())
            .expect("nested archive fixture");
        writer
            .write_all(&innermost)
            .expect("nested archive fixture");
        writer.finish().expect("nested archive fixture");
    }
    let outer_path = root.path().join("outer.zip");
    let mut writer =
        ZipWriter::new(std::fs::File::create(&outer_path).expect("nested archive fixture"));
    writer
        .start_file("mid.zip", SimpleFileOptions::default())
        .expect("nested archive fixture");
    writer.write_all(&middle).expect("nested archive fixture");
    writer.finish().expect("nested archive fixture");

    let deep = Location::parse(&format!(
        "{}!/mid.zip!/deep.zip!",
        zip_location(&outer_path).uri.trim_end_matches('!')
    ))
    .expect("nested archive fixture");
    let provider = ArchiveFileSystemProvider::new();
    let page = provider
        .list(&deep, ListOptions::default(), CancellationToken::new())
        .await
        .expect("list two levels deep");
    assert_eq!(page.entries[0].name, "a.txt");
    assert!(page.entries[0].read_only);
    assert!(
        provider
            .create_directory(&deep, "x", CancellationToken::new())
            .await
            .is_err()
    );
}

/// Reads `secret.txt` from `archive_path` three times: with no password, a wrong one and the
/// right one, and checks each answer the user would see.
async fn assert_password_flow(archive_path: &std::path::Path) {
    let provider = ArchiveFileSystemProvider::new();
    let root_location = zip_location(archive_path);
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: root_location.join("secret.txt").expect("entry location"),
    };

    let missing = provider.open_read(&entry, CancellationToken::new()).await;
    assert!(
        matches!(missing, Err(VfsError::CredentialRequired)),
        "no password: {missing:?}",
        missing = missing.err()
    );

    provider
        .cache_password(&root_location, "wrong".to_owned())
        .expect("cache wrong password");
    let wrong = provider.open_read(&entry, CancellationToken::new()).await;
    assert!(
        matches!(wrong, Err(VfsError::InvalidCredential)),
        "wrong password: {wrong:?}",
        wrong = wrong.err()
    );

    provider
        .cache_password(&root_location, "correct".to_owned())
        .expect("cache correct password");
    let mut reader = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .expect("read with the correct password");
    let mut content = Vec::new();
    reader.read_to_end(&mut content).await.expect("read secret");
    assert_eq!(content, b"classified");
}

fn encrypted_seven_zip(path: &std::path::Path, encrypt_names: bool) {
    let mut writer = sevenz_rust2::ArchiveWriter::create(path).expect("create 7z fixture");
    writer.set_content_methods(vec![
        sevenz_rust2::encoder_options::AesEncoderOptions::new("correct".into()).into(),
        sevenz_rust2::EncoderMethod::LZMA2.into(),
    ]);
    writer.set_encrypt_header(encrypt_names);
    writer
        .push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("secret.txt"),
            Some(&b"classified"[..]),
        )
        .expect("add encrypted entry");
    writer.finish().expect("finish 7z fixture");
}

fn encrypted_rar(path: &std::path::Path, encrypt_names: bool) {
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .password(Some(b"correct".to_vec()))
        .header_encryption(encrypt_names);
    builder
        .add_bytes(
            b"secret.txt".to_vec(),
            b"classified".to_vec(),
            Some(0),
            None,
        )
        .expect("add encrypted entry");
    builder
        .write_to_path(path, None)
        .expect("write RAR fixture");
}

#[tokio::test]
async fn encrypted_seven_zip_contents_ask_for_and_check_the_password() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("encrypted.7z");
    encrypted_seven_zip(&path, false);
    assert_password_flow(&path).await;
}

#[tokio::test]
async fn seven_zip_with_encrypted_names_asks_for_and_checks_the_password() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("names.7z");
    encrypted_seven_zip(&path, true);
    assert_password_flow(&path).await;
}

#[tokio::test]
async fn encrypted_rar_contents_ask_for_and_check_the_password() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("encrypted.rar");
    encrypted_rar(&path, false);
    assert_password_flow(&path).await;
}

#[tokio::test]
async fn rar_with_encrypted_names_asks_for_and_checks_the_password() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("names.rar");
    encrypted_rar(&path, true);
    assert_password_flow(&path).await;
}
