//! Browsing a ZIP through ranged reads (task 0499): listing and reading one entry fetch a small
//! part of the file, counted by the reader.

use std::{io::Write, sync::Arc};

use fm_archive::{RangeReader, list_remote_zip, read_remote_zip_entry};
use fm_domain::{EntryKind, Location};
use fm_vfs::EntryRef;
use fm_vfs_local::LocalFileSystemProvider;
use tempfile::tempdir;
use tokio_util::sync::CancellationToken;
use zip::{ZipWriter, write::SimpleFileOptions};

const BIG_ENTRY: usize = 64 * 1024 * 1024;

fn fixture(path: &std::path::Path) {
    let file = std::fs::File::create(path).expect("create zip");
    let mut writer = ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer
        .start_file("big/blob.bin", stored)
        .expect("start blob");
    let block = vec![0_u8; 1024 * 1024];
    for _ in 0..BIG_ENTRY / block.len() {
        writer.write_all(&block).expect("write blob");
    }
    writer.start_file("notes.txt", stored).expect("start notes");
    writer.write_all(b"hello remote zip").expect("write notes");
    writer.add_directory("docs", stored).expect("directory");
    writer.finish().expect("finish zip");
}

fn reader(path: &std::path::Path) -> RangeReader {
    let location = Location::from_native_path(path).expect("absolute path");
    let size = std::fs::metadata(path).expect("metadata").len();
    let entry = EntryRef {
        id: fm_domain::EntryId::from(uuid::Uuid::new_v4()),
        location,
    };
    RangeReader::new(
        Arc::new(LocalFileSystemProvider),
        entry,
        size,
        CancellationToken::new(),
    )
    .expect("range reader")
}

#[tokio::test(flavor = "multi_thread")]
async fn listing_a_large_zip_reads_only_its_directory() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("large.zip");
    fixture(&path);
    let reader = reader(&path);
    let stats = reader.stats();

    let entries = tokio::task::spawn_blocking(move || list_remote_zip(reader, ""))
        .await
        .expect("join")
        .expect("list");

    let names: Vec<_> = entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kind))
        .collect();
    assert_eq!(
        names,
        [
            ("big", EntryKind::Directory),
            ("docs", EntryKind::Directory),
            ("notes.txt", EntryKind::File)
        ]
    );
    assert!(
        stats.bytes() < 1024 * 1024,
        "listing read {} bytes of a {} byte archive",
        stats.bytes(),
        BIG_ENTRY
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_one_small_entry_fetches_only_its_blocks() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("large.zip");
    fixture(&path);
    let reader = reader(&path);
    let stats = reader.stats();

    let bytes =
        tokio::task::spawn_blocking(move || read_remote_zip_entry(reader, "notes.txt", 1024))
            .await
            .expect("join")
            .expect("read entry");

    assert_eq!(bytes, b"hello remote zip");
    assert!(
        stats.bytes() < 2 * 1024 * 1024,
        "read {} bytes for a 16 byte entry",
        stats.bytes()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_reader_stops() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("large.zip");
    fixture(&path);
    let location = Location::from_native_path(&path).expect("absolute path");
    let cancellation = CancellationToken::new();
    let reader = RangeReader::new(
        Arc::new(LocalFileSystemProvider),
        EntryRef {
            id: fm_domain::EntryId::from(uuid::Uuid::new_v4()),
            location,
        },
        std::fs::metadata(&path).expect("metadata").len(),
        cancellation.clone(),
    )
    .expect("range reader");
    cancellation.cancel();
    let result = tokio::task::spawn_blocking(move || list_remote_zip(reader, ""))
        .await
        .expect("join");
    assert!(result.is_err());
}

mod through_the_provider {
    use super::*;
    use fm_archive::{ArchiveFileSystemProvider, RemoteArchiveSource, remote_archive_root};
    use fm_vfs::{FileSystemProvider, ListOptions, ProviderCapabilities};
    use tokio::io::AsyncReadExt;

    fn provider() -> ArchiveFileSystemProvider {
        ArchiveFileSystemProvider::new().with_remote_source(RemoteArchiveSource::new(|_| {
            Ok(Arc::new(LocalFileSystemProvider))
        }))
    }

    fn small_zip(path: &std::path::Path) {
        let mut writer = ZipWriter::new(std::fs::File::create(path).expect("create"));
        let options = SimpleFileOptions::default();
        writer.start_file("dir/a.txt", options).expect("start");
        writer.write_all(b"0123456789").expect("write");
        writer.finish().expect("finish");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn lists_and_reads_a_zip_on_another_provider() {
        let root = tempdir().expect("temporary root");
        let path = root.path().join("remote file.zip");
        small_zip(&path);
        let archive_root =
            remote_archive_root(&Location::from_native_path(&path).expect("location"));
        let provider = provider();

        let top = provider
            .list(
                &archive_root,
                ListOptions {
                    page_size: 100,
                    continuation_token: None,
                },
                CancellationToken::new(),
            )
            .await
            .expect("list root");
        assert_eq!(top.entries.len(), 1);
        assert_eq!(top.entries[0].name, "dir");

        let file = Location::new(
            archive_root.provider_id.clone(),
            format!("{}dir/a.txt", archive_root.uri),
        );
        let entry = EntryRef {
            id: fm_domain::EntryId::from(uuid::Uuid::new_v4()),
            location: file,
        };
        let mut stream = provider
            .read_range(&entry, 3, Some(4), CancellationToken::new())
            .await
            .expect("range");
        let mut text = String::new();
        stream.read_to_string(&mut text).await.expect("read");
        assert_eq!(text, "3456");
        assert!(
            !provider
                .capabilities_for(&entry.location)
                .expect("capabilities")
                .contains(ProviderCapabilities::WRITE)
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_stored_entry_beyond_the_memory_limit_is_still_range_readable() {
        let root = tempdir().expect("temporary root");
        let path = root.path().join("huge.zip");
        let mut writer = ZipWriter::new(std::fs::File::create(&path).expect("create"));
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        writer.start_file("huge.bin", stored).expect("start");
        let block = vec![7_u8; 1024 * 1024];
        for _ in 0..300 {
            writer.write_all(&block).expect("write");
        }
        writer.write_all(b"TAIL").expect("tail");
        writer.finish().expect("finish");
        let archive_root =
            remote_archive_root(&Location::from_native_path(&path).expect("location"));
        let entry = EntryRef {
            id: fm_domain::EntryId::from(uuid::Uuid::new_v4()),
            location: Location::new(
                archive_root.provider_id.clone(),
                format!("{}huge.bin", archive_root.uri),
            ),
        };

        let mut stream = provider()
            .read_range(&entry, 300 * 1024 * 1024, Some(4), CancellationToken::new())
            .await
            .expect("range");
        let mut tail = Vec::new();
        stream.read_to_end(&mut tail).await.expect("read");

        assert_eq!(tail, b"TAIL");
    }

    #[tokio::test]
    async fn without_a_source_a_remote_location_is_unsupported() {
        let root = remote_archive_root(&Location::parse("sftp://host/a.zip").expect("uri"));
        let result = ArchiveFileSystemProvider::new()
            .list(
                &root,
                ListOptions {
                    page_size: 10,
                    continuation_token: None,
                },
                CancellationToken::new(),
            )
            .await;
        assert!(result.is_err());
    }
}
