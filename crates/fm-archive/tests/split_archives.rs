//! Split and multi-volume archives (task 0448): byte splits, spanned ZIP and multi-volume RAR.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use fm_archive::{ArchiveFileSystemProvider, VolumeRole, volume_role};
use fm_domain::{EntryId, EntryKind, Location};
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions, VfsError};
use tempfile::tempdir;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn archive_location(path: &Path) -> Location {
    let file = Location::from_native_path(path).expect("temporary path is absolute");
    Location::parse(&format!("archive://{}!", &file.uri["file://".len()..]))
        .expect("archive URI is valid")
}

/// Deterministic, poorly compressible bytes.
fn noise(length: usize, seed: u32) -> Vec<u8> {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect()
}

const FIRST: &str = "docs/first.bin";
const SECOND: &str = "second.txt";

fn first_bytes() -> Vec<u8> {
    noise(9_000, 1)
}

fn second_bytes() -> Vec<u8> {
    noise(5_000, 2)
}

fn zip_bytes() -> Vec<u8> {
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer
        .start_file(
            FIRST,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .expect("start first entry");
    writer.write_all(&first_bytes()).expect("write first entry");
    writer
        .start_file(SECOND, SimpleFileOptions::default())
        .expect("start second entry");
    writer
        .write_all(&second_bytes())
        .expect("write second entry");
    writer.finish().expect("finish zip").into_inner()
}

fn seven_zip_bytes(directory: &Path) -> Vec<u8> {
    let path = directory.join("source.7z");
    let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create 7z fixture");
    for (name, bytes) in [(FIRST, first_bytes()), (SECOND, second_bytes())] {
        writer
            .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(&bytes[..]))
            .expect("add 7z entry");
    }
    writer.finish().expect("finish 7z fixture");
    let bytes = std::fs::read(&path).expect("read 7z fixture");
    std::fs::remove_file(path).expect("remove source 7z");
    bytes
}

/// Writes `bytes` as `base.001`, `base.002`, ... and returns the part paths.
fn write_byte_split(directory: &Path, base: &str, bytes: &[u8], chunk: usize) -> Vec<PathBuf> {
    bytes
        .chunks(chunk)
        .enumerate()
        .map(|(index, part)| {
            let path = directory.join(format!("{base}.{:03}", index + 1));
            std::fs::write(&path, part).expect("write split part");
            path
        })
        .collect()
}

fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Re-lays a single-disk ZIP out as a spanned set (`.z01`, ..., `.zip`) with a spanning marker
/// and a `disk_size` limit, giving entries on several disks and one straddling a boundary.
fn write_spanned_zip(directory: &Path, stem: &str, zip: &[u8], disk_size: usize) -> Vec<PathBuf> {
    let eocd = zip.len() - 22;
    assert_eq!(
        le32(zip, eocd),
        0x0605_4b50,
        "fixture has no archive comment"
    );
    let entries = le16(zip, eocd + 10);
    let directory_offset = le32(zip, eocd + 16) as usize;
    let mut stream = b"PK\x07\x08".to_vec();
    stream.extend_from_slice(&zip[..directory_offset]);
    let disks = stream.len().div_ceil(disk_size).max(1);
    let last_start = (disks - 1) * disk_size;

    let mut central = zip[directory_offset..eocd].to_vec();
    let mut at = 0;
    while at < central.len() {
        let local = le32(&central, at + 42) as usize + 4;
        let disk = (local / disk_size).min(disks - 1);
        central[at + 34..at + 36].copy_from_slice(&(disk as u16).to_le_bytes());
        central[at + 42..at + 46]
            .copy_from_slice(&((local - disk * disk_size) as u32).to_le_bytes());
        at += 46
            + usize::from(le16(&central, at + 28))
            + usize::from(le16(&central, at + 30))
            + usize::from(le16(&central, at + 32));
    }
    let mut last = stream[last_start..].to_vec();
    let directory_on_disk = last.len() as u32;
    last.extend_from_slice(&central);
    last.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    last.extend_from_slice(&((disks - 1) as u16).to_le_bytes());
    last.extend_from_slice(&((disks - 1) as u16).to_le_bytes());
    last.extend_from_slice(&entries.to_le_bytes());
    last.extend_from_slice(&entries.to_le_bytes());
    last.extend_from_slice(&(central.len() as u32).to_le_bytes());
    last.extend_from_slice(&directory_on_disk.to_le_bytes());
    last.extend_from_slice(&0_u16.to_le_bytes());

    let mut paths = Vec::new();
    for disk in 0..disks - 1 {
        let path = directory.join(format!("{stem}.z{:02}", disk + 1));
        std::fs::write(&path, &stream[disk * disk_size..(disk + 1) * disk_size])
            .expect("write spanned part");
        paths.push(path);
    }
    let path = directory.join(format!("{stem}.zip"));
    std::fs::write(&path, last).expect("write last spanned part");
    paths.push(path);
    paths
}

/// Builds a multi-volume RAR 5 set and returns its volumes' bytes in order.
fn rar_volumes(password: Option<&[u8]>) -> Vec<Vec<u8>> {
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .password(password.map(<[u8]>::to_vec))
        .volume_size(Some(4096));
    for (name, bytes) in [(FIRST, first_bytes()), (SECOND, second_bytes())] {
        builder
            .add_bytes(name.as_bytes().to_vec(), bytes, Some(0), None)
            .expect("add RAR entry");
    }
    let volumes = builder.build_volumes(None).expect("build RAR volumes");
    assert!(volumes.len() >= 3, "fixture must span several volumes");
    volumes
}

fn write_rar_parts(directory: &Path, stem: &str, volumes: &[Vec<u8>]) {
    for (index, bytes) in volumes.iter().enumerate() {
        std::fs::write(
            directory.join(format!("{stem}.part{}.rar", index + 1)),
            bytes,
        )
        .expect("write RAR volume");
    }
}

async fn read_entry(provider: &ArchiveFileSystemProvider, root: &Location, name: &str) -> Vec<u8> {
    let entry = EntryRef {
        id: EntryId::new(),
        location: name.split('/').fold(root.clone(), |location, segment| {
            location.join(segment).expect("entry location")
        }),
    };
    let mut reader = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .unwrap_or_else(|error| panic!("open {name}: {error}"));
    let mut content = Vec::new();
    reader.read_to_end(&mut content).await.expect("read entry");
    content
}

/// Lists the root and reads both entries, expecting the fixture content.
async fn assert_fixture(first_part: &Path) {
    assert_fixture_with(first_part, true).await;
}

async fn assert_fixture_with(first_part: &Path, check_summary: bool) {
    let provider = ArchiveFileSystemProvider::new();
    let root = archive_location(first_part);
    let page = provider
        .list(&root, ListOptions::default(), CancellationToken::new())
        .await
        .expect("list the set");
    let mut names: Vec<_> = page
        .entries
        .iter()
        .map(|entry| (entry.name.clone(), entry.kind))
        .collect();
    names.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(
        names,
        vec![
            ("docs".to_owned(), EntryKind::Directory),
            (SECOND.to_owned(), EntryKind::File)
        ]
    );
    let second = page
        .entries
        .iter()
        .find(|entry| entry.name == SECOND)
        .expect("second entry");
    assert_eq!(second.size, Some(second_bytes().len() as u64));
    assert_eq!(read_entry(&provider, &root, FIRST).await, first_bytes());
    assert_eq!(read_entry(&provider, &root, SECOND).await, second_bytes());
    if !check_summary {
        return;
    }
    let metadata = provider
        .summary_metadata(&root)
        .await
        .expect("summary metadata");
    assert!(metadata.compressed_size.is_some_and(|size| size > 0));
}

#[tokio::test]
async fn zip_byte_split_opens_as_one_archive() {
    let root = tempdir().expect("temporary root");
    let parts = write_byte_split(root.path(), "data.zip", &zip_bytes(), 3_000);
    assert!(parts.len() >= 4);
    assert_fixture(&parts[0]).await;
}

#[tokio::test]
async fn seven_zip_byte_split_opens_as_one_archive() {
    let root = tempdir().expect("temporary root");
    let parts = write_byte_split(root.path(), "data.7z", &seven_zip_bytes(root.path()), 2_500);
    assert!(parts.len() >= 4);
    assert_fixture(&parts[0]).await;
}

#[tokio::test]
async fn bare_numbered_split_is_detected_by_content() {
    let root = tempdir().expect("temporary root");
    let parts = write_byte_split(root.path(), "data", &seven_zip_bytes(root.path()), 4_000);
    assert_fixture(&parts[0]).await;
}

#[tokio::test]
async fn spanned_zip_opens_from_the_first_and_the_last_part() {
    let root = tempdir().expect("temporary root");
    let parts = write_spanned_zip(root.path(), "span", &zip_bytes(), 4_096);
    assert!(parts.len() >= 4);
    assert_fixture(&parts[0]).await;
    assert_fixture(parts.last().expect("last part")).await;
}

#[tokio::test]
async fn multi_volume_rar_opens_with_part_names() {
    let root = tempdir().expect("temporary root");
    write_rar_parts(root.path(), "set", &rar_volumes(None));
    assert_fixture(&root.path().join("set.part1.rar")).await;
}

#[tokio::test]
async fn multi_volume_rar_opens_with_old_style_names() {
    let root = tempdir().expect("temporary root");
    for (index, bytes) in rar_volumes(None).iter().enumerate() {
        let name = if index == 0 {
            "old.rar".to_owned()
        } else {
            format!("old.r{:02}", index - 1)
        };
        std::fs::write(root.path().join(name), bytes).expect("write RAR volume");
    }
    assert_fixture(&root.path().join("old.rar")).await;
}

fn assert_missing(error: Option<VfsError>, file: &str) {
    match error {
        Some(VfsError::NotFound { location }) => assert_eq!(
            Path::new(&location)
                .file_name()
                .and_then(|name| name.to_str()),
            Some(file),
            "missing part should be {file}, got {location}"
        ),
        other => panic!("expected a not-found error naming {file}, got {other:?}"),
    }
}

async fn list_error(path: &Path) -> Option<VfsError> {
    ArchiveFileSystemProvider::new()
        .list(
            &archive_location(path),
            ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .err()
}

#[tokio::test]
async fn missing_byte_split_part_is_named() {
    let root = tempdir().expect("temporary root");
    let parts = write_byte_split(root.path(), "data.7z", &seven_zip_bytes(root.path()), 2_500);
    std::fs::remove_file(&parts[1]).expect("remove part 2");
    assert_missing(list_error(&parts[0]).await, "data.7z.002");
}

#[tokio::test]
async fn missing_spanned_zip_part_is_named() {
    let root = tempdir().expect("temporary root");
    let parts = write_spanned_zip(root.path(), "span", &zip_bytes(), 4_096);
    std::fs::remove_file(&parts[1]).expect("remove z02");
    assert_missing(list_error(&parts[0]).await, "span.z02");

    let tail = tempdir().expect("second root");
    let parts = write_spanned_zip(tail.path(), "span", &zip_bytes(), 4_096);
    let last_numbered = parts.len() - 1;
    std::fs::remove_file(&parts[last_numbered - 1]).expect("remove the part before the end");
    assert_missing(
        list_error(&parts[0]).await,
        &format!("span.z{last_numbered:02}"),
    );

    let ends = tempdir().expect("third root");
    let parts = write_spanned_zip(ends.path(), "span", &zip_bytes(), 4_096);
    std::fs::remove_file(parts.last().expect("last")).expect("remove zip");
    assert_missing(list_error(&parts[0]).await, "span.zip");
}

#[tokio::test]
async fn missing_rar_volume_is_named() {
    let root = tempdir().expect("temporary root");
    write_rar_parts(root.path(), "set", &rar_volumes(None));
    std::fs::remove_file(root.path().join("set.part2.rar")).expect("remove volume 2");
    assert_missing(
        list_error(&root.path().join("set.part1.rar")).await,
        "set.part2.rar",
    );
}

#[tokio::test]
async fn only_the_first_part_is_enterable() {
    let root = tempdir().expect("temporary root");
    let parts = write_byte_split(root.path(), "data.7z", &seven_zip_bytes(root.path()), 4_000);
    assert_eq!(
        volume_role(&parts[0]).expect("role"),
        VolumeRole::FirstPart { parts: parts.len() }
    );
    assert_eq!(
        volume_role(&parts[1]).expect("role"),
        VolumeRole::FollowingPart {
            first: parts[0].clone()
        }
    );
    assert!(list_error(&parts[1]).await.is_some());
    assert_eq!(
        volume_role(&root.path().join("unrelated.txt")).expect("role"),
        VolumeRole::Standalone
    );

    let zip_root = tempdir().expect("zip root");
    let spanned = write_spanned_zip(zip_root.path(), "span", &zip_bytes(), 4_096);
    assert_eq!(
        volume_role(&spanned[1]).expect("role"),
        VolumeRole::FollowingPart {
            first: spanned[0].clone()
        }
    );

    let rar_root = tempdir().expect("rar root");
    write_rar_parts(rar_root.path(), "set", &rar_volumes(None));
    assert!(matches!(
        volume_role(&rar_root.path().join("set.part2.rar")).expect("role"),
        VolumeRole::FollowingPart { .. }
    ));
}

#[tokio::test]
async fn a_plain_zip_is_not_a_set() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("plain.zip");
    std::fs::write(&path, zip_bytes()).expect("write zip");
    assert_eq!(volume_role(&path).expect("role"), VolumeRole::Standalone);
    assert_fixture(&path).await;
}

#[tokio::test]
async fn split_sets_are_read_only() {
    let root = tempdir().expect("temporary root");
    let parts = write_byte_split(root.path(), "data.zip", &zip_bytes(), 3_000);
    let provider = ArchiveFileSystemProvider::new();
    let capabilities = provider
        .capabilities_for(&archive_location(&parts[0]))
        .expect("capabilities");
    assert!(!capabilities.contains(fm_vfs::ProviderCapabilities::WRITE));
}

async fn assert_password_flow(first_part: &Path) {
    let provider = ArchiveFileSystemProvider::new();
    let root = archive_location(first_part);
    let entry = EntryRef {
        id: EntryId::new(),
        location: root.join("secret.txt").expect("entry location"),
    };
    let missing = provider.open_read(&entry, CancellationToken::new()).await;
    assert!(
        matches!(missing, Err(VfsError::CredentialRequired)),
        "no password: {:?}",
        missing.err()
    );
    provider
        .cache_password(&root, "wrong".to_owned())
        .expect("cache wrong password");
    let wrong = provider.open_read(&entry, CancellationToken::new()).await;
    assert!(
        matches!(wrong, Err(VfsError::InvalidCredential)),
        "wrong password: {:?}",
        wrong.err()
    );
    provider
        .cache_password(&root, "correct".to_owned())
        .expect("cache correct password");
    assert_eq!(
        read_entry(&provider, &root, "secret.txt").await,
        b"classified"
    );
}

#[tokio::test]
async fn encrypted_seven_zip_split_checks_the_password() {
    let root = tempdir().expect("temporary root");
    let path = root.path().join("enc.7z");
    let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create 7z");
    writer.set_content_methods(vec![
        sevenz_rust2::encoder_options::AesEncoderOptions::new("correct".into()).into(),
        sevenz_rust2::EncoderMethod::LZMA2.into(),
    ]);
    writer
        .push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("secret.txt"),
            Some(&b"classified"[..]),
        )
        .expect("add entry");
    writer.finish().expect("finish 7z");
    let bytes = std::fs::read(&path).expect("read 7z");
    std::fs::remove_file(&path).expect("remove 7z");
    let parts = write_byte_split(root.path(), "enc.7z", &bytes, 40);
    assert!(parts.len() > 2);
    assert_password_flow(&parts[0]).await;
}

#[tokio::test]
async fn encrypted_multi_volume_rar_checks_the_password() {
    let root = tempdir().expect("temporary root");
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .password(Some(b"correct".to_vec()))
        .volume_size(Some(4096));
    builder
        .add_bytes(
            b"secret.txt".to_vec(),
            b"classified".to_vec(),
            Some(0),
            None,
        )
        .expect("add entry");
    builder
        .add_bytes(b"filler.bin".to_vec(), noise(12_000, 3), Some(0), None)
        .expect("add filler");
    let volumes = builder.build_volumes(None).expect("build volumes");
    write_rar_parts(root.path(), "enc", &volumes);
    assert_password_flow(&root.path().join("enc.part1.rar")).await;
}

#[test]
fn listing_roles_fold_every_kind_into_one_leader() {
    use fm_archive::{ListingRole, listing_role};
    let root = tempdir().expect("temporary root");
    let bytes = write_byte_split(root.path(), "data.7z", &seven_zip_bytes(root.path()), 4_000);
    assert_eq!(
        listing_role(&bytes[0]),
        ListingRole::Leader {
            parts: bytes.clone()
        }
    );
    assert_eq!(listing_role(&bytes[1]), ListingRole::Folded);

    let zip_root = tempdir().expect("zip root");
    let spanned = write_spanned_zip(zip_root.path(), "span", &zip_bytes(), 4_096);
    let last = spanned.last().expect("last").clone();
    assert_eq!(
        listing_role(&last),
        ListingRole::Leader {
            parts: spanned.clone()
        }
    );
    assert_eq!(listing_role(&spanned[0]), ListingRole::Folded);
    assert_eq!(listing_role(&spanned[1]), ListingRole::Folded);

    let rar_root = tempdir().expect("rar root");
    write_rar_parts(rar_root.path(), "set", &rar_volumes(None));
    assert!(matches!(
        listing_role(&rar_root.path().join("set.part1.rar")),
        ListingRole::Leader { .. }
    ));
    assert_eq!(
        listing_role(&rar_root.path().join("set.part2.rar")),
        ListingRole::Folded
    );

    // A broken set and an ordinary file stay as they are.
    std::fs::remove_file(&bytes[1]).expect("remove part 2");
    assert_eq!(listing_role(&bytes[0]), ListingRole::Standalone);
    assert_eq!(
        listing_role(&root.path().join("plain.txt")),
        ListingRole::Standalone
    );
}

fn tar_bytes() -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (name, bytes) in [(FIRST, first_bytes()), (SECOND, second_bytes())] {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, name, &bytes[..])
            .expect("append tar entry");
    }
    builder.into_inner().expect("finish tar")
}

#[tokio::test]
async fn split_tar_families_open_through_the_concatenated_parts() {
    let plain = tar_bytes();
    let gzip = {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&plain).expect("gzip");
        encoder.finish().expect("finish gzip")
    };
    let bzip2 = {
        let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
        encoder.write_all(&plain).expect("bzip2");
        encoder.finish().expect("finish bzip2")
    };
    let xz = {
        let mut encoder = xz2::write::XzEncoder::new(Vec::new(), 1);
        encoder.write_all(&plain).expect("xz");
        encoder.finish().expect("finish xz")
    };
    for (base, bytes) in [
        ("a.tar", plain),
        ("b.tar.gz", gzip),
        ("c.tar.bz2", bzip2),
        ("d.tar.xz", xz),
    ] {
        let root = tempdir().expect("temporary root");
        let parts = write_byte_split(root.path(), base, &bytes, 3_000);
        assert!(parts.len() >= 2, "{base} should span several parts");
        assert_fixture_with(&parts[0], false).await;
    }
}

fn stored_zip(second: &[u8]) -> Vec<u8> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer.start_file(FIRST, options).expect("start first");
    writer.write_all(&first_bytes()).expect("write first");
    writer.start_file(SECOND, options).expect("start second");
    writer.write_all(second).expect("write second");
    writer.finish().expect("finish zip").into_inner()
}

#[tokio::test]
async fn cached_expansion_is_dropped_when_any_part_changes() {
    let root = tempdir().expect("temporary root");
    let original = stored_zip(&second_bytes());
    let parts = write_byte_split(root.path(), "data.zip", &original, 4_000);
    let provider = ArchiveFileSystemProvider::new();
    let location = archive_location(&parts[0]);
    assert_eq!(
        read_entry(&provider, &location, SECOND).await,
        second_bytes()
    );

    // Change only a later part: same lengths, different bytes inside the second entry.
    let replacement = noise(5_000, 99);
    let changed = stored_zip(&replacement);
    assert_eq!(changed.len(), original.len());
    let last = parts.last().expect("last part");
    let offset = (parts.len() - 1) * 4_000;
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(last, &changed[offset..]).expect("rewrite last part");
    let middle = &parts[parts.len() - 2];
    std::fs::write(middle, &changed[offset - 4_000..offset]).expect("rewrite middle part");
    assert_eq!(read_entry(&provider, &location, SECOND).await, replacement);
}

/// The same sets on another provider, read through ranges (task 0499).
mod on_a_server {
    use super::*;
    use fm_archive::{RemoteArchiveSource, remote_archive_root};
    use fm_vfs_local::LocalFileSystemProvider;
    use std::sync::Arc;

    fn provider() -> ArchiveFileSystemProvider {
        ArchiveFileSystemProvider::new().with_remote_source(RemoteArchiveSource::new(|_| {
            Ok(Arc::new(LocalFileSystemProvider))
        }))
    }

    fn root_of(path: &Path) -> Location {
        remote_archive_root(&Location::from_native_path(path).expect("location"))
    }

    fn options() -> ListOptions {
        ListOptions {
            page_size: 100,
            continuation_token: None,
        }
    }

    async fn assert_remote_fixture(first_part: &Path) {
        let provider = provider();
        let root = root_of(first_part);
        let page = provider
            .list(&root, options(), CancellationToken::new())
            .await
            .expect("list remote set");
        let names: Vec<_> = page
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["docs", SECOND]);
        assert_eq!(read_entry(&provider, &root, FIRST).await, first_bytes());
        assert_eq!(read_entry(&provider, &root, SECOND).await, second_bytes());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_byte_split_zip_and_seven_zip_are_read() {
        let root = tempdir().expect("temporary root");
        let zip = write_byte_split(root.path(), "set.zip", &zip_bytes(), 4_000);
        assert_remote_fixture(&zip[0]).await;
        let seven = write_byte_split(root.path(), "set.7z", &seven_zip_bytes(root.path()), 4_000);
        assert_remote_fixture(&seven[0]).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_spanned_zip_is_read() {
        let root = tempdir().expect("temporary root");
        let parts = write_spanned_zip(root.path(), "span", &zip_bytes(), 4_096);
        assert_remote_fixture(parts.last().expect("last part")).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_multi_volume_rar_is_read_from_its_first_part_only() {
        let root = tempdir().expect("temporary root");
        write_rar_parts(root.path(), "set", &rar_volumes(None));
        assert_remote_fixture(&root.path().join("set.part1.rar")).await;

        let later = provider()
            .list(
                &root_of(&root.path().join("set.part2.rar")),
                options(),
                CancellationToken::new(),
            )
            .await;
        assert!(
            matches!(&later, Err(VfsError::Io { message }) if message.contains("set.part1.rar")),
            "{later:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_missing_part_is_named() {
        let root = tempdir().expect("temporary root");
        let parts = write_byte_split(root.path(), "set.zip", &zip_bytes(), 3_000);
        std::fs::remove_file(&parts[1]).expect("remove a part");
        let listed = provider()
            .list(&root_of(&parts[0]), options(), CancellationToken::new())
            .await;
        assert!(
            matches!(&listed, Err(VfsError::NotFound { location }) if location == "set.zip.002"),
            "{listed:?}"
        );
    }
}
