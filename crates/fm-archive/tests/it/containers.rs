//! Read-only container formats beyond ZIP/7z/RAR/tar (task 0497): ar/`.deb`, cpio, RPM, CAB and
//! ISO 9660 images, each built byte by byte in the test.

use std::io::Write;

use fm_archive::{ArchiveFileSystemProvider, ArchiveLimits};
use fm_domain::{EntryId, EntryKind, Location};
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions, VfsError};
use tempfile::tempdir;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

fn archive_location(path: &std::path::Path) -> Location {
    let file = Location::from_native_path(path).expect("temporary path is absolute");
    Location::parse(&format!("archive://{}!", &file.uri["file://".len()..]))
        .expect("archive URI is valid")
}

async fn list(
    provider: &ArchiveFileSystemProvider,
    location: &Location,
) -> Result<Vec<(String, EntryKind)>, VfsError> {
    let page = provider
        .list(location, ListOptions::default(), CancellationToken::new())
        .await?;
    Ok(page
        .entries
        .into_iter()
        .map(|entry| (entry.name, entry.kind))
        .collect())
}

async fn read(
    provider: &ArchiveFileSystemProvider,
    location: &Location,
) -> Result<Vec<u8>, VfsError> {
    let mut reader = provider
        .open_read(
            &EntryRef {
                id: EntryId::new(),
                location: location.clone(),
            },
            CancellationToken::new(),
        )
        .await?;
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
    Ok(bytes)
}

fn names(listed: &[(String, EntryKind)]) -> Vec<&str> {
    listed.iter().map(|(name, _)| name.as_str()).collect()
}

// ------------------------------------------------------------------------------------------ ar

fn ar_member(name: &str, data: &[u8]) -> Vec<u8> {
    let mut bytes = format!(
        "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        1_700_000_000,
        0,
        0,
        644,
        data.len()
    )
    .into_bytes();
    bytes.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        bytes.push(b'\n');
    }
    bytes
}

/// A `.deb` is an ar archive: `debian-binary`, then the control and data tarballs.
fn deb_bytes() -> Vec<u8> {
    let mut bytes = b"!<arch>\n".to_vec();
    bytes.extend(ar_member("debian-binary", b"2.0\n"));
    bytes.extend(ar_member("control.tar.gz", b"control bytes"));
    bytes.extend(ar_member("/", b"symbol table"));
    bytes.extend(ar_member("//", b"a-member-with-a-long-name.txt/\n"));
    bytes.extend(ar_member("/0", b"long member"));
    bytes
}

#[tokio::test]
async fn deb_and_ar_archives_list_and_read_their_members() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("tool_1.0_amd64.deb");
    std::fs::write(&path, deb_bytes()).expect("write deb");
    let provider = ArchiveFileSystemProvider::new();
    let archive = archive_location(&path);

    let listed = list(&provider, &archive).await.expect("list deb");
    assert_eq!(
        names(&listed),
        [
            "a-member-with-a-long-name.txt",
            "control.tar.gz",
            "debian-binary"
        ]
    );
    assert_eq!(
        read(&provider, &archive.join("debian-binary").expect("child"))
            .await
            .expect("read member"),
        b"2.0\n"
    );
    assert_eq!(
        read(
            &provider,
            &archive
                .join("a-member-with-a-long-name.txt")
                .expect("child")
        )
        .await
        .expect("read long-named member"),
        b"long member"
    );
}

// ---------------------------------------------------------------------------------------- cpio

fn cpio_entry(name: &str, mode: u32, data: &[u8]) -> Vec<u8> {
    let name_size = name.len() + 1;
    let mut bytes = format!(
        "070701{:08x}{mode:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{name_size:08x}{:08x}",
        1, 0, 0, 1, 1_700_000_000_u32, data.len(), 0, 0, 0, 0, 0
    )
    .into_bytes();
    bytes.extend_from_slice(name.as_bytes());
    bytes.push(0);
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    bytes.extend_from_slice(data);
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    bytes
}

fn cpio_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(cpio_entry("./usr", 0o040_755, b""));
    bytes.extend(cpio_entry("./usr/bin", 0o040_755, b""));
    bytes.extend(cpio_entry("./usr/bin/tool", 0o100_755, b"#!/bin/sh\n"));
    bytes.extend(cpio_entry("./usr/bin/alias", 0o120_777, b"tool"));
    bytes.extend(cpio_entry("TRAILER!!!", 0, b""));
    bytes
}

#[tokio::test]
async fn cpio_archives_list_files_and_skip_symlinks() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("initramfs.cpio");
    std::fs::write(&path, cpio_bytes()).expect("write cpio");
    let provider = ArchiveFileSystemProvider::new();
    let archive = archive_location(&path);

    assert_eq!(
        list(&provider, &archive).await.expect("list root"),
        [("usr".to_owned(), EntryKind::Directory)]
    );
    let bin = archive
        .join("usr")
        .expect("child")
        .join("bin")
        .expect("child");
    assert_eq!(
        names(&list(&provider, &bin).await.expect("list bin")),
        ["tool"],
        "the symlink is not listed"
    );
    assert_eq!(
        read(&provider, &bin.join("tool").expect("child"))
            .await
            .expect("read tool"),
        b"#!/bin/sh\n"
    );
}

// ----------------------------------------------------------------------------------------- rpm

fn rpm_bytes(payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0_u8; 96];
    bytes[..4].copy_from_slice(&[0xed, 0xab, 0xee, 0xdb]);
    // Signature header and metadata header, both empty: magic, reserved, 0 entries, 0 data bytes.
    for _ in 0..2 {
        bytes.extend_from_slice(&[0x8e, 0xad, 0xe8, 0x01, 0, 0, 0, 0]);
        bytes.extend_from_slice(&[0; 8]);
    }
    bytes.extend_from_slice(payload);
    bytes
}

#[tokio::test]
async fn rpm_packages_list_their_compressed_cpio_payload() {
    let root = tempdir().expect("temporary root");
    let provider = ArchiveFileSystemProvider::new();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&cpio_bytes()).expect("write payload");
    let zstd = ruzstd::encoding::compress_to_vec(
        cpio_bytes().as_slice(),
        ruzstd::encoding::CompressionLevel::Fastest,
    );
    for (name, payload) in [
        ("gzip.rpm", gzip.finish().expect("finish gzip")),
        ("zstd.rpm", zstd),
        ("plain.rpm", cpio_bytes()),
    ] {
        let path = root.path().join(name);
        std::fs::write(&path, rpm_bytes(&payload)).expect("write rpm");
        let archive = archive_location(&path);
        let bin = archive
            .join("usr")
            .expect("child")
            .join("bin")
            .expect("child");
        assert_eq!(
            names(&list(&provider, &bin).await.expect("list rpm payload")),
            ["tool"],
            "{name}"
        );
        assert_eq!(
            read(&provider, &bin.join("tool").expect("child"))
                .await
                .expect("read rpm file"),
            b"#!/bin/sh\n",
            "{name}"
        );
    }
}

// ----------------------------------------------------------------------------------------- cab

#[tokio::test]
async fn cab_archives_list_and_read_their_files() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("setup.cab");
    let mut builder = cab::CabinetBuilder::new();
    let folder = builder.add_folder(cab::CompressionType::MsZip);
    folder.add_file("docs\\hello.txt");
    folder.add_file("readme.txt");
    let mut writer = builder
        .build(std::fs::File::create(&path).expect("create cab"))
        .expect("start cab");
    while let Some(mut file) = writer.next_file().expect("next cab file") {
        let content: &[u8] = if file.file_name().ends_with("hello.txt") {
            b"hello cab"
        } else {
            b"read me"
        };
        file.write_all(content).expect("write cab file");
    }
    writer.finish().expect("finish cab");

    let provider = ArchiveFileSystemProvider::new();
    let archive = archive_location(&path);
    assert_eq!(
        list(&provider, &archive).await.expect("list cab"),
        [
            ("docs".to_owned(), EntryKind::Directory),
            ("readme.txt".to_owned(), EntryKind::File)
        ]
    );
    assert_eq!(
        read(
            &provider,
            &archive
                .join("docs")
                .expect("child")
                .join("hello.txt")
                .expect("child")
        )
        .await
        .expect("read cab file"),
        b"hello cab"
    );
}

// ----------------------------------------------------------------------------------------- iso

const SECTOR: usize = 2048;

fn iso_record(name: &[u8], lba: u32, size: u32, is_dir: bool, system_use: &[u8]) -> Vec<u8> {
    let padding = usize::from(name.len().is_multiple_of(2));
    let length = 33 + name.len() + padding + system_use.len();
    let mut record = vec![0_u8; length];
    record[0] = u8::try_from(length).expect("short record");
    record[2..6].copy_from_slice(&lba.to_le_bytes());
    record[6..10].copy_from_slice(&lba.to_be_bytes());
    record[10..14].copy_from_slice(&size.to_le_bytes());
    record[14..18].copy_from_slice(&size.to_be_bytes());
    record[18..25].copy_from_slice(&[125, 6, 1, 12, 30, 0, 0]);
    record[25] = if is_dir { 2 } else { 0 };
    record[32] = u8::try_from(name.len()).expect("short name");
    record[33..33 + name.len()].copy_from_slice(name);
    let start = 33 + name.len() + padding;
    record[start..].copy_from_slice(system_use);
    record
}

fn rock_ridge_name(name: &str) -> Vec<u8> {
    let mut entry = vec![
        b'N',
        b'M',
        u8::try_from(5 + name.len()).expect("short"),
        1,
        0,
    ];
    entry.extend_from_slice(name.as_bytes());
    if !entry.len().is_multiple_of(2) {
        entry.push(0);
    }
    entry
}

fn utf16(name: &str) -> Vec<u8> {
    name.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

/// A small image: root with `DOCS/` holding one file. `joliet` adds a supplementary descriptor;
/// otherwise names are the ISO ones with a Rock Ridge `NM` for the file.
fn iso_bytes(joliet: bool) -> Vec<u8> {
    let content = b"disc file";
    let (dir_name, file_name): (Vec<u8>, Vec<u8>) = if joliet {
        (utf16("Dokumente"), utf16("Résumé.txt"))
    } else {
        (b"DOCS".to_vec(), b"README.TXT;1".to_vec())
    };
    let system_use = if joliet {
        Vec::new()
    } else {
        rock_ridge_name("Readme.txt")
    };

    // Sectors: 16 PVD, 17 SVD (Joliet) or terminator, 18 terminator, 19 root, 20 DOCS, 21 data.
    let root_dir = {
        let mut sector = vec![0_u8; SECTOR];
        let mut offset = 0;
        for record in [
            iso_record(&[0], 19, 2048, true, &[]),
            iso_record(&[1], 19, 2048, true, &[]),
            iso_record(&dir_name, 20, 2048, true, &[]),
        ] {
            sector[offset..offset + record.len()].copy_from_slice(&record);
            offset += record.len();
        }
        sector
    };
    let docs_dir = {
        let mut sector = vec![0_u8; SECTOR];
        let mut offset = 0;
        for record in [
            iso_record(&[0], 20, 2048, true, &[]),
            iso_record(&[1], 19, 2048, true, &[]),
            iso_record(&file_name, 21, content.len() as u32, false, &system_use),
        ] {
            sector[offset..offset + record.len()].copy_from_slice(&record);
            offset += record.len();
        }
        sector
    };
    let descriptor = |kind: u8, escape: &[u8]| {
        let mut sector = vec![0_u8; SECTOR];
        sector[0] = kind;
        sector[1..6].copy_from_slice(b"CD001");
        sector[6] = 1;
        sector[88..88 + escape.len()].copy_from_slice(escape);
        let root = iso_record(&[0], 19, 2048, true, &[]);
        sector[156..156 + root.len()].copy_from_slice(&root);
        sector
    };
    let terminator = {
        let mut sector = vec![0_u8; SECTOR];
        sector[0] = 255;
        sector[1..6].copy_from_slice(b"CD001");
        sector
    };

    let mut image = vec![0_u8; 16 * SECTOR];
    image.extend(descriptor(1, &[]));
    if joliet {
        image.extend(descriptor(2, b"%/E"));
    }
    image.extend(terminator);
    image.resize(19 * SECTOR, 0);
    image.extend(root_dir);
    image.extend(docs_dir);
    let mut data = vec![0_u8; SECTOR];
    data[..content.len()].copy_from_slice(content);
    image.extend(data);
    image
}

#[tokio::test]
async fn iso_images_list_and_read_with_rock_ridge_and_joliet_names() {
    let root = tempdir().expect("temporary root");
    let provider = ArchiveFileSystemProvider::new();
    for (name, joliet, dir, file) in [
        ("plain.iso", false, "DOCS", "Readme.txt"),
        ("joliet.iso", true, "Dokumente", "Résumé.txt"),
    ] {
        let path = root.path().join(name);
        std::fs::write(&path, iso_bytes(joliet)).expect("write iso");
        let archive = archive_location(&path);
        assert_eq!(
            list(&provider, &archive).await.expect("list iso"),
            [(dir.to_owned(), EntryKind::Directory)],
            "{name}"
        );
        let folder = archive.join(dir).expect("child");
        assert_eq!(
            names(&list(&provider, &folder).await.expect("list iso folder")),
            [file],
            "{name}"
        );
        assert_eq!(
            read(&provider, &folder.join(file).expect("child"))
                .await
                .expect("read iso file"),
            b"disc file",
            "{name}"
        );
    }
}

/// A directory record that points back at its own extent must not loop forever.
#[tokio::test]
async fn an_iso_directory_that_contains_itself_is_refused() {
    let root = tempdir().expect("temporary root");
    let mut image = iso_bytes(false);
    // Point DOCS' extent at the root directory's sector (19): the walk meets sector 19 twice.
    let position = image[19 * SECTOR..20 * SECTOR]
        .windows(4)
        .position(|window| window == b"DOCS")
        .expect("DOCS record");
    let lba_at = 19 * SECTOR + position - 33 + 2;
    image[lba_at..lba_at + 4].copy_from_slice(&19_u32.to_le_bytes());
    let path = root.path().join("loop.iso");
    std::fs::write(&path, image).expect("write iso");

    let provider = ArchiveFileSystemProvider::new();
    let error = list(&provider, &archive_location(&path))
        .await
        .expect_err("a directory loop is refused");
    assert!(matches!(error, VfsError::Io { .. }), "{error:?}");
}

#[tokio::test]
async fn container_entries_respect_the_entry_size_limit() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("big.deb");
    std::fs::write(&path, deb_bytes()).expect("write deb");
    let provider = ArchiveFileSystemProvider::with_limits(ArchiveLimits {
        max_uncompressed_entry_bytes: 3,
        max_expansion_ratio: 1_000,
    });
    let error = read(
        &provider,
        &archive_location(&path)
            .join("debian-binary")
            .expect("child"),
    )
    .await
    .expect_err("the member is larger than the limit");
    assert!(
        matches!(error, VfsError::ArchiveResourceLimit { .. }),
        "{error:?}"
    );
}

/// macOS only: a real disk image is attached read-only, listed and detached again.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_dmg_is_browsed_through_a_read_only_attach_and_detached_again() {
    let root = tempdir().expect("temporary root");
    let source = root.path().join("source");
    std::fs::create_dir_all(source.join("docs")).expect("source folder");
    std::fs::write(source.join("docs/hello.txt"), b"hello dmg").expect("source file");
    std::os::unix::fs::symlink("/etc/hosts", source.join("link")).expect("symlink");
    let image = root.path().join("sample.dmg");
    let created = std::process::Command::new("hdiutil")
        .args(["create", "-quiet", "-srcfolder"])
        .arg(&source)
        .args(["-volname", "ProcyonTest", "-format", "UDRO"])
        .arg(&image)
        .status()
        .expect("run hdiutil");
    assert!(created.success(), "hdiutil create failed");

    let provider = ArchiveFileSystemProvider::new();
    let archive = archive_location(&image);
    assert_eq!(
        list(&provider, &archive).await.expect("list dmg"),
        [("docs".to_owned(), EntryKind::Directory)],
        "the symlink is not listed"
    );
    assert_eq!(
        read(
            &provider,
            &archive
                .join("docs")
                .expect("child")
                .join("hello.txt")
                .expect("child")
        )
        .await
        .expect("read dmg file"),
        b"hello dmg"
    );
    let attached = std::process::Command::new("hdiutil")
        .arg("info")
        .output()
        .expect("hdiutil info");
    assert!(
        !String::from_utf8_lossy(&attached.stdout).contains("ProcyonTest"),
        "the image is detached after each operation"
    );
}

#[tokio::test]
async fn compressing_containers_respect_the_expansion_limit() {
    let root = tempdir().expect("temporary root");
    let content = vec![0_u8; 200_000];

    let cab_path = root.path().join("bomb.cab");
    let mut builder = cab::CabinetBuilder::new();
    builder
        .add_folder(cab::CompressionType::MsZip)
        .add_file("zeros");
    let mut writer = builder
        .build(std::fs::File::create(&cab_path).expect("create cab"))
        .expect("start cab");
    while let Some(mut file) = writer.next_file().expect("next cab file") {
        file.write_all(&content).expect("write cab file");
    }
    writer.finish().expect("finish cab");

    let mut cpio = cpio_entry("./zeros", 0o100_644, &content);
    cpio.extend(cpio_entry("TRAILER!!!", 0, b""));
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gzip.write_all(&cpio).expect("write payload");
    let rpm_path = root.path().join("bomb.rpm");
    std::fs::write(&rpm_path, rpm_bytes(&gzip.finish().expect("finish gzip"))).expect("write rpm");

    let provider = ArchiveFileSystemProvider::with_limits(ArchiveLimits {
        max_uncompressed_entry_bytes: 1_000_000,
        max_expansion_ratio: 20,
    });
    for path in [cab_path, rpm_path] {
        let error = read(
            &provider,
            &archive_location(&path).join("zeros").expect("child"),
        )
        .await
        .expect_err("expands too far");
        assert!(
            matches!(
                error,
                VfsError::ArchiveResourceLimit {
                    kind: "expansionRatio"
                }
            ),
            "{}: {error:?}",
            path.display()
        );
    }
}

#[tokio::test]
async fn the_data_tarball_of_a_deb_opens_as_a_folder() {
    let root = tempdir().expect("temporary root");
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_size(5);
    header.set_mode(0o644);
    tar.append_data(&mut header, "usr/hello", &b"hello"[..])
        .expect("append");
    let data = tar
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gzip");
    let mut deb = b"!<arch>\n".to_vec();
    deb.extend(ar_member("debian-binary", b"2.0\n"));
    deb.extend(ar_member("data.tar.gz", &data));
    let path = root.path().join("tool.deb");
    std::fs::write(&path, deb).expect("write deb");

    let provider = ArchiveFileSystemProvider::new();
    let inner = archive_location(&path).join("data.tar.gz").expect("member");
    let nested = Location {
        provider_id: inner.provider_id.clone(),
        uri: format!("{}!/", inner.uri),
    };
    let usr = nested.join("usr").expect("child");

    assert_eq!(
        names(&list(&provider, &usr).await.expect("list data tarball")),
        ["hello"]
    );
}

#[tokio::test]
async fn mail_attachments_are_listed_and_read_like_archive_members() {
    let directory = tempdir().expect("temporary directory");
    let path = directory.path().join("report.eml");
    std::fs::write(
        &path,
        "Subject: figures\nContent-Type: multipart/mixed; boundary=b\n\n--b\n\nbody\n--b\n\
         Content-Disposition: attachment; filename=\"../../figures.csv\"\n\na,b\n--b--\n",
    )
    .expect("write mail");
    let provider = ArchiveFileSystemProvider::new();
    let root = archive_location(&path);

    let listed = list(&provider, &root).await.expect("list");
    assert_eq!(names(&listed), ["figures.csv"]);
    let inner = Location::parse(&format!("{}/figures.csv", root.uri)).expect("URI");
    assert_eq!(read(&provider, &inner).await.expect("read"), b"a,b");
}
