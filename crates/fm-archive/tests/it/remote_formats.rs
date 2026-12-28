//! Browsing 7z, ISO and tar archives on another provider through ranged reads (task 0499).

use std::{io::Write, sync::Arc};

use fm_archive::{BlockCache, RangeReader, list_remote_archive, read_remote_archive};
use fm_domain::{EntryId, EntryKind, Location};
use fm_vfs::EntryRef;
use fm_vfs_local::LocalFileSystemProvider;
use tempfile::tempdir;
use tokio_util::sync::CancellationToken;

fn reader(path: &std::path::Path) -> RangeReader {
    RangeReader::new(
        Arc::new(LocalFileSystemProvider),
        EntryRef {
            id: EntryId::new(),
            location: Location::from_native_path(path).expect("absolute path"),
        },
        std::fs::metadata(path).expect("metadata").len(),
        CancellationToken::new(),
    )
    .expect("range reader")
}

/// Incompressible bytes, so the archive really is as large as it says.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seven_zip_is_listed_and_read_without_downloading_it() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("big.7z");
    {
        let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create 7z");
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("big/blob.bin"),
                Some(noise(16 * 1024 * 1024).as_slice()),
            )
            .expect("push blob");
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("notes.txt"),
                Some(b"hello remote 7z".as_slice()),
            )
            .expect("push notes");
        writer.finish().expect("finish 7z");
    }
    let listing = reader(&path);
    let stats = listing.stats();
    let names = tokio::task::spawn_blocking(move || list_remote_archive(listing, ""))
        .await
        .expect("join")
        .expect("list 7z");
    assert_eq!(
        names
            .iter()
            .map(|entry| (entry.name.as_str(), entry.kind))
            .collect::<Vec<_>>(),
        [
            ("big", EntryKind::Directory),
            ("notes.txt", EntryKind::File)
        ]
    );
    assert!(
        stats.bytes() < 1024 * 1024,
        "listing read {} bytes of a 16 MiB archive",
        stats.bytes()
    );

    let bytes = tokio::task::spawn_blocking({
        let reader = reader(&path);
        move || read_remote_archive(reader, "notes.txt", 1024)
    })
    .await
    .expect("join")
    .expect("read 7z entry");
    assert_eq!(bytes, b"hello remote 7z");
}

fn iso_record(name: &[u8], lba: u32, size: u32, is_dir: bool) -> Vec<u8> {
    let padding = usize::from(name.len().is_multiple_of(2));
    let length = 33 + name.len() + padding;
    let mut record = vec![0_u8; length];
    record[0] = u8::try_from(length).expect("short record");
    record[2..6].copy_from_slice(&lba.to_le_bytes());
    record[10..14].copy_from_slice(&size.to_le_bytes());
    record[18..25].copy_from_slice(&[125, 6, 1, 12, 30, 0, 0]);
    record[25] = if is_dir { 2 } else { 0 };
    record[32] = u8::try_from(name.len()).expect("short name");
    record[33..33 + name.len()].copy_from_slice(name);
    record
}

#[tokio::test(flavor = "multi_thread")]
async fn an_iso_is_listed_from_its_directory_records_only() {
    const SECTOR: usize = 2048;
    let content = b"disc file";
    let mut image = vec![0_u8; 16 * SECTOR];
    let mut descriptor = vec![0_u8; SECTOR];
    descriptor[0] = 1;
    descriptor[1..6].copy_from_slice(b"CD001");
    let root = iso_record(&[0], 18, 2048, true);
    descriptor[156..156 + root.len()].copy_from_slice(&root);
    image.extend(descriptor);
    let mut terminator = vec![0_u8; SECTOR];
    terminator[0] = 255;
    terminator[1..6].copy_from_slice(b"CD001");
    image.extend(terminator);
    let mut directory = vec![0_u8; SECTOR];
    let mut offset = 0;
    for record in [
        iso_record(&[0], 18, 2048, true),
        iso_record(&[1], 18, 2048, true),
        iso_record(b"HELLO.TXT;1", 19, content.len() as u32, false),
    ] {
        directory[offset..offset + record.len()].copy_from_slice(&record);
        offset += record.len();
    }
    image.extend(directory);
    let mut data = vec![0_u8; SECTOR];
    data[..content.len()].copy_from_slice(content);
    image.extend(data);
    // The rest of the disc: 32 MiB that a listing must not touch.
    image.resize(image.len() + 32 * 1024 * 1024, 0);
    let root_dir = tempdir().expect("temporary root");
    let path = root_dir.path().join("disc.iso");
    std::fs::write(&path, image).expect("write iso");

    let listing = reader(&path);
    let stats = listing.stats();
    let entries = tokio::task::spawn_blocking(move || list_remote_archive(listing, ""))
        .await
        .expect("join")
        .expect("list iso");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "HELLO.TXT");
    assert!(
        stats.bytes() < 1024 * 1024,
        "listing read {} bytes of a 32 MiB image",
        stats.bytes()
    );
    let bytes = tokio::task::spawn_blocking({
        let reader = reader(&path);
        move || read_remote_archive(reader, "HELLO.TXT", 1024)
    })
    .await
    .expect("join")
    .expect("read iso file");
    assert_eq!(bytes, content);
}

#[tokio::test(flavor = "multi_thread")]
async fn tar_gz_streams_through_the_provider_without_a_download_and_can_be_cancelled() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("logs.tar.gz");
    {
        let encoder = flate2::write::GzEncoder::new(
            std::fs::File::create(&path).expect("create"),
            flate2::Compression::fast(),
        );
        let mut builder = tar::Builder::new(encoder);
        for (name, data) in [("logs/a.txt", &b"alpha"[..]), ("logs/b.txt", &b"beta"[..])] {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, name, data)
                .expect("append");
        }
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip")
            .flush()
            .expect("flush");
    }
    let entries = tokio::task::spawn_blocking({
        let reader = reader(&path);
        move || list_remote_archive(reader, "logs")
    })
    .await
    .expect("join")
    .expect("list tar.gz");
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["a.txt", "b.txt"]
    );
    let bytes = tokio::task::spawn_blocking({
        let reader = reader(&path);
        move || read_remote_archive(reader, "logs/b.txt", 1024)
    })
    .await
    .expect("join")
    .expect("read tar.gz entry");
    assert_eq!(bytes, b"beta");

    let cancellation = CancellationToken::new();
    let cancelled = RangeReader::new(
        Arc::new(LocalFileSystemProvider),
        EntryRef {
            id: EntryId::new(),
            location: Location::from_native_path(&path).expect("absolute path"),
        },
        std::fs::metadata(&path).expect("metadata").len(),
        cancellation.clone(),
    )
    .expect("range reader");
    cancellation.cancel();
    let result = tokio::task::spawn_blocking(move || list_remote_archive(cancelled, ""))
        .await
        .expect("join");
    assert!(result.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_block_cache_serves_the_second_reader_without_requests() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("notes.7z");
    {
        let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create 7z");
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("notes.txt"),
                Some(b"shared".as_slice()),
            )
            .expect("push");
        writer.finish().expect("finish");
    }
    let cache = Arc::new(BlockCache::new(8));
    let first = reader(&path).with_cache(Arc::clone(&cache));
    let first_stats = first.stats();
    tokio::task::spawn_blocking(move || list_remote_archive(first, ""))
        .await
        .expect("join")
        .expect("first listing");
    assert!(first_stats.requests() > 0);

    let second = reader(&path).with_cache(cache);
    let second_stats = second.stats();
    tokio::task::spawn_blocking(move || list_remote_archive(second, ""))
        .await
        .expect("join")
        .expect("second listing");
    assert_eq!(
        second_stats.requests(),
        0,
        "every block came from the cache"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_tar_reports_progress_once_and_keeps_its_listing() {
    use fm_archive::{ArchiveFileSystemProvider, RemoteArchiveSource, remote_archive_root};
    use fm_vfs::{FileSystemProvider, ListOptions};
    use std::sync::Mutex;

    let root = tempdir().expect("temporary root");
    let path = root.path().join("big.tar");
    {
        let mut builder = tar::Builder::new(std::fs::File::create(&path).expect("create"));
        let data = noise(3 * 1024 * 1024);
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, "dir/blob.bin", data.as_slice())
            .expect("append");
        builder.finish().expect("finish");
    }
    let size = std::fs::metadata(&path).expect("metadata").len();
    let reports = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&reports);
    let provider = ArchiveFileSystemProvider::new()
        .with_remote_source(RemoteArchiveSource::new(|_| {
            Ok(Arc::new(LocalFileSystemProvider))
        }))
        .with_scan_observer(move |location, update| {
            if update.done {
                return;
            }
            seen.lock().expect("reports").push((
                location.uri.clone(),
                update.bytes_read,
                update.total_bytes,
            ));
        });
    let archive = remote_archive_root(&Location::from_native_path(&path).expect("location"));
    let options = || ListOptions {
        page_size: 100,
        continuation_token: None,
    };
    let top = provider
        .list(&archive, options(), CancellationToken::new())
        .await
        .expect("list root");
    assert_eq!(top.entries[0].name, "dir");
    let first = reports.lock().expect("reports").clone();
    assert!(first.len() >= 3, "one report per MiB: {first:?}");
    assert!(first.windows(2).all(|pair| pair[0].1 < pair[1].1));
    assert!(
        first
            .iter()
            .all(|(uri, read, total)| *uri == archive.uri && *total == size && read <= total)
    );

    let folder = Location::new(archive.provider_id.clone(), format!("{}dir", archive.uri));
    let inside = provider
        .list(&folder, options(), CancellationToken::new())
        .await
        .expect("list folder");
    assert_eq!(inside.entries[0].name, "blob.bin");
    assert_eq!(
        reports.lock().expect("reports").len(),
        first.len(),
        "the folder comes from the kept listing"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seven_zip_entry_is_read_without_the_files_before_it() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("blocks.7z");
    {
        let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create 7z");
        for (name, data) in [
            ("first.bin", noise(16 * 1024 * 1024)),
            ("last.txt", b"wanted".to_vec()),
        ] {
            writer
                .push_archive_entry(
                    sevenz_rust2::ArchiveEntry::new_file(name),
                    Some(data.as_slice()),
                )
                .expect("push");
        }
        writer.finish().expect("finish 7z");
    }
    let entry = reader(&path);
    let stats = entry.stats();
    let bytes = tokio::task::spawn_blocking(move || read_remote_archive(entry, "last.txt", 64))
        .await
        .expect("join")
        .expect("read entry");
    assert_eq!(bytes, b"wanted");
    assert!(stats.bytes() < 1024 * 1024, "read {} bytes", stats.bytes());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replaced_tar_of_the_same_size_is_listed_again() {
    use fm_archive::{ArchiveFileSystemProvider, RemoteArchiveSource, remote_archive_root};
    use fm_vfs::{FileSystemProvider, ListOptions};

    let root = tempdir().expect("temporary root");
    let path = root.path().join("small.tar");
    let write = |name: &str, age: u64| {
        let mut builder = tar::Builder::new(std::fs::File::create(&path).expect("create"));
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, name, &b"x"[..])
            .expect("append");
        let file = builder.into_inner().expect("finish");
        file.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(age))
            .expect("set time");
    };
    let provider =
        ArchiveFileSystemProvider::new().with_remote_source(RemoteArchiveSource::new(|_| {
            Ok(Arc::new(LocalFileSystemProvider))
        }));
    let archive = remote_archive_root(&Location::from_native_path(&path).expect("location"));
    for (name, age) in [("old.txt", 1_000), ("new.txt", 2_000)] {
        write(name, age);
        let page = provider
            .list(
                &archive,
                ListOptions {
                    page_size: 10,
                    continuation_token: None,
                },
                CancellationToken::new(),
            )
            .await
            .expect("list");
        assert_eq!(page.entries[0].name, name);
    }
}
