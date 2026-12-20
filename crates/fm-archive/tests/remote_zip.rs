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
