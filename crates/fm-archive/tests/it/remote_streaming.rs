//! Reading entries of a remote archive as they are decoded, and remote RAR (task 0499).

use std::{io::Write, path::Path, sync::Arc};

use fm_archive::{ArchiveFileSystemProvider, RemoteArchiveSource, remote_archive_root};
use fm_domain::{EntryId, Location};
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions, VfsError};
use fm_vfs_local::LocalFileSystemProvider;
use tempfile::tempdir;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

fn provider() -> ArchiveFileSystemProvider {
    ArchiveFileSystemProvider::new().with_remote_source(RemoteArchiveSource::new(|_| {
        Ok(Arc::new(LocalFileSystemProvider))
    }))
}

fn root_of(path: &Path) -> Location {
    remote_archive_root(&Location::from_native_path(path).expect("location"))
}

fn entry(root: &Location, name: &str) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location: Location::new(root.provider_id.clone(), format!("{}{name}", root.uri)),
    }
}

/// Bytes that differ along their length, so a wrong offset shows.
fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index / 7 % 251) as u8).collect()
}

/// Incompressible bytes.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 1_u32;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        })
        .collect()
}

async fn read_all(provider: &ArchiveFileSystemProvider, entry: &EntryRef) -> Vec<u8> {
    let mut stream = provider
        .open_read(entry, CancellationToken::new())
        .await
        .expect("open");
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.expect("read");
    bytes
}

async fn assert_streams(path: &Path, name: &str, content: &[u8]) {
    let provider = provider();
    let file = entry(&root_of(path), name);
    assert!(read_all(&provider, &file).await == content, "whole entry");

    let mut stream = provider
        .read_range(&file, 100_000, Some(70_000), CancellationToken::new())
        .await
        .expect("range");
    let mut part = Vec::new();
    stream.read_to_end(&mut part).await.expect("read range");
    assert!(part == content[100_000..170_000], "asked-for range");

    let missing = provider
        .open_read(
            &entry(&root_of(path), "no/such.bin"),
            CancellationToken::new(),
        )
        .await;
    assert!(matches!(
        missing,
        Err(VfsError::NotFound { .. }) | Err(VfsError::Io { .. })
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compressed_zip_entry_is_streamed() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("a.zip");
    let content = pattern(3 * 1024 * 1024);
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).expect("create"));
    writer
        .start_file("dir/a.bin", zip::write::SimpleFileOptions::default())
        .expect("start");
    writer.write_all(&content).expect("write");
    writer.finish().expect("finish");
    assert_streams(&path, "dir/a.bin", &content).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_solid_seven_zip_entry_is_streamed() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("a.7z");
    let content = pattern(2 * 1024 * 1024);
    let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create");
    writer
        .push_archive_entries(
            vec![
                sevenz_rust2::ArchiveEntry::new_file("first.bin"),
                sevenz_rust2::ArchiveEntry::new_file("second.bin"),
            ],
            vec![
                sevenz_rust2::SourceReader::new(std::io::Cursor::new(pattern(500_000))),
                sevenz_rust2::SourceReader::new(std::io::Cursor::new(content.clone())),
            ],
        )
        .expect("push");
    writer.finish().expect("finish");
    assert_streams(&path, "second.bin", &content).await;
}

fn tar_gz(path: &Path, content: &[u8]) {
    let encoder = flate2::write::GzEncoder::new(
        std::fs::File::create(path).expect("create"),
        flate2::Compression::fast(),
    );
    let mut builder = tar::Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_size(content.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "dir/a.bin", content)
        .expect("append");
    builder
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gzip");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tar_entry_is_streamed_and_a_damaged_one_fails_instead_of_ending_short() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("a.tar.gz");
    // Noise, so that cutting the compressed file really loses data.
    let content = noise(2 * 1024 * 1024);
    tar_gz(&path, &content);
    assert_streams(&path, "dir/a.bin", &content).await;

    let whole = std::fs::read(&path).expect("read");
    std::fs::write(&path, &whole[..whole.len() / 2]).expect("truncate");
    let provider = provider();
    let outcome = provider
        .open_read(
            &entry(&root_of(&path), "dir/a.bin"),
            CancellationToken::new(),
        )
        .await;
    let failed = match outcome {
        Err(_) => true,
        Ok(mut stream) => stream.read_to_end(&mut Vec::new()).await.is_err(),
    };
    assert!(failed, "a truncated archive must not read as a short file");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rar_is_listed_and_read_on_the_provider() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("a.rar");
    let content = noise(1024 * 1024);
    let mut builder =
        rars::Builder::new(rars::ArchiveVersion::Rar50).volume_size(Some(8 * 1024 * 1024));
    builder
        .add_bytes(b"dir/a.bin".to_vec(), content.clone(), Some(0), None)
        .expect("add");
    let volumes = builder.build_volumes(None).expect("build");
    std::fs::write(&path, &volumes[0]).expect("write");
    let provider = provider();
    let page = provider
        .list(
            &root_of(&path),
            ListOptions {
                page_size: 100,
                continuation_token: None,
            },
            CancellationToken::new(),
        )
        .await
        .expect("list");
    assert_eq!(page.entries[0].name, "dir");
    assert_streams(&path, "dir/a.bin", &content).await;
}
