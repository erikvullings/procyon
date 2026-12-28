//! Browsing archives on S3 without downloading them (task 0499): the S3 fixture serves ranged
//! reads, and the reader counts what a listing asked for.

use std::{
    io::{Seek, SeekFrom, Write},
    sync::Arc,
};

use async_trait::async_trait;
use fm_archive::{RangeReader, list_remote_archive, read_remote_archive};
use fm_domain::{EntryId, EntryKind, Location};
use fm_vfs::{EntryRef, FileSystemProvider, VfsError, WriteOptions};
use fm_vfs_s3::fixture::{
    FIXTURE_ACCESS_KEY_ID, FIXTURE_BUCKET, FIXTURE_REGION, FIXTURE_SECRET_ACCESS_KEY, S3Fixture,
};
use fm_vfs_s3::{S3ConnectionParameters, S3ConnectionResolver, S3FileSystemProvider};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

const CONNECTION_ID: &str = "11111111-1111-4111-8111-111111111111";
const BLOB: usize = 24 * 1024 * 1024;
const GIB: usize = 1024 * 1024 * 1024;

/// Seeks over blocks of zeros instead of writing them, so a huge stored entry costs neither
/// memory nor disk.
struct SkipZeros<W>(W);

impl<W: Write + Seek> Write for SkipZeros<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() >= 4096 && bytes.iter().all(|byte| *byte == 0) {
            self.0.seek(SeekFrom::Current(bytes.len() as i64))?;
            Ok(bytes.len())
        } else {
            self.0.write(bytes)
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl<W: Seek> Seek for SkipZeros<W> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(position)
    }
}

/// Writes a ZIP of a 1 GiB stored entry and a small `notes.txt`; returns the ZIP's length.
fn gib_zip<W: Write + Seek>(out: W, notes: &[u8]) -> u64 {
    let mut writer = zip::ZipWriter::new(SkipZeros(out));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file("big/blob.bin", stored).expect("blob");
    let zeros = vec![0_u8; 1024 * 1024];
    for _ in 0..GIB / zeros.len() {
        writer.write_all(&zeros).expect("write blob");
    }
    writer.start_file("notes.txt", stored).expect("notes");
    writer.write_all(notes).expect("write notes");
    let mut out = writer.finish().expect("finish");
    out.stream_position().expect("length")
}

struct FixedResolver {
    endpoint: String,
}

#[async_trait]
impl S3ConnectionResolver for FixedResolver {
    async fn resolve(&self, _connection_id: &str) -> Result<S3ConnectionParameters, VfsError> {
        Ok(S3ConnectionParameters {
            endpoint: Some(self.endpoint.clone()),
            region: FIXTURE_REGION.to_owned(),
            bucket: FIXTURE_BUCKET.to_owned(),
            access_key_id: FIXTURE_ACCESS_KEY_ID.to_owned(),
            secret_access_key: FIXTURE_SECRET_ACCESS_KEY.to_owned(),
        })
    }
}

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

async fn upload(provider: &S3FileSystemProvider, key: &str, bytes: &[u8]) -> Location {
    let location = Location::parse(&format!("s3://{CONNECTION_ID}/{key}")).expect("s3 location");
    let mut writer = provider
        .open_write(
            &location,
            WriteOptions {
                overwrite: true,
                ..Default::default()
            },
            CancellationToken::new(),
        )
        .await
        .expect("open_write");
    writer.write_all(bytes).await.expect("write");
    writer.shutdown().await.expect("shutdown");
    location
}

async fn reader(provider: &Arc<S3FileSystemProvider>, location: &Location) -> RangeReader {
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    let size = provider
        .file_size(&entry, CancellationToken::new())
        .await
        .expect("file size");
    RangeReader::new(
        Arc::clone(provider) as Arc<dyn FileSystemProvider>,
        entry,
        size,
        CancellationToken::new(),
    )
    .expect("range reader")
}

async fn s3() -> (S3Fixture, Arc<S3FileSystemProvider>) {
    let fixture = S3Fixture::start().await;
    let resolver = Arc::new(FixedResolver {
        endpoint: fixture.endpoint.clone(),
    });
    (fixture, Arc::new(S3FileSystemProvider::new(resolver)))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_zip_on_s3_is_listed_by_reading_less_than_a_megabyte() {
    let (fixture, provider) = s3().await;
    // Zeroed pages that are never written stay unallocated.
    let mut cursor = std::io::Cursor::new(vec![0_u8; GIB + 4096]);
    let length = gib_zip(&mut cursor, b"hello s3 zip");
    let mut bytes = cursor.into_inner();
    bytes.truncate(usize::try_from(length).expect("fits"));
    let size = bytes.len();
    fixture.insert_object("archives/big.zip", bytes);
    let location =
        Location::parse(&format!("s3://{CONNECTION_ID}/archives/big.zip")).expect("s3 location");

    let listing = reader(&provider, &location).await;
    let stats = listing.stats();
    let entries = tokio::task::spawn_blocking(move || list_remote_archive(listing, ""))
        .await
        .expect("join")
        .expect("list zip on s3");
    assert_eq!(
        entries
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
        "listing read {} bytes of a {size} byte archive",
        stats.bytes()
    );

    let entry = reader(&provider, &location).await;
    let content =
        tokio::task::spawn_blocking(move || read_remote_archive(entry, "notes.txt", 1024))
            .await
            .expect("join")
            .expect("read zip entry on s3");
    assert_eq!(content, b"hello s3 zip");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seven_zip_on_s3_is_listed_by_reading_less_than_a_megabyte() {
    let (_fixture, provider) = s3().await;
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("big.7z");
    {
        let mut writer = sevenz_rust2::ArchiveWriter::create(&path).expect("create 7z");
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("blob.bin"),
                Some(noise(BLOB).as_slice()),
            )
            .expect("push blob");
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("notes.txt"),
                Some(b"hello s3 7z".as_slice()),
            )
            .expect("push notes");
        writer.finish().expect("finish 7z");
    }
    let bytes = std::fs::read(&path).expect("read 7z");
    let location = upload(&provider, "archives/big.7z", &bytes).await;

    let listing = reader(&provider, &location).await;
    let stats = listing.stats();
    let entries = tokio::task::spawn_blocking(move || list_remote_archive(listing, ""))
        .await
        .expect("join")
        .expect("list 7z on s3");
    assert_eq!(entries.len(), 2);
    assert!(
        stats.bytes() < 1024 * 1024,
        "listing read {} bytes of a {} byte archive",
        stats.bytes(),
        bytes.len()
    );
}

mod sftp {
    //! The same listing over SFTP, against the in-process SSH fixture.

    use super::*;
    use fm_ssh::fixture::{FIXTURE_PASSWORD, FIXTURE_USERNAME, SshFixture};
    use fm_ssh::{
        InMemoryKnownHostsStore, KnownHostsStore, SshConnectTarget, SshConnectionManager,
        SshConnectionParameters, SshCredential, SshHostKeyPolicy,
    };
    use fm_vfs_sftp::{SftpFileSystemProvider, SshConnectionResolver};

    struct Resolver {
        address: std::net::SocketAddr,
    }

    #[async_trait]
    impl SshConnectionResolver for Resolver {
        async fn allows_server_commands(&self, _connection_id: &str) -> bool {
            false
        }

        async fn resolve(&self, _connection_id: &str) -> Result<SshConnectionParameters, VfsError> {
            Ok(SshConnectionParameters {
                target: SshConnectTarget {
                    host: self.address.ip().to_string(),
                    port: self.address.port(),
                    username: FIXTURE_USERNAME.to_owned(),
                },
                credential: SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
                host_key_policy: SshHostKeyPolicy::PromptOnFirstUse,
                keepalive: None,
                jump: None,
            })
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_zip_on_sftp_is_listed_by_reading_less_than_a_megabyte() {
        let fixture = SshFixture::start().await;
        let known_hosts = Arc::new(InMemoryKnownHostsStore::new());
        known_hosts
            .accept(CONNECTION_ID, fixture.host_key_fingerprint.clone())
            .await
            .expect("trust the fixture host key");
        let provider = Arc::new(SftpFileSystemProvider::new(
            Arc::new(SshConnectionManager::new(known_hosts)),
            Arc::new(Resolver {
                address: fixture.addr,
            }),
        ));

        let seeded = std::fs::File::create(fixture.path("big.zip")).expect("seed zip");
        let length = gib_zip(seeded, b"hello sftp zip");
        let location =
            Location::parse(&format!("sftp://{CONNECTION_ID}/big.zip")).expect("sftp location");

        let entry = EntryRef {
            id: EntryId::new(),
            location,
        };
        let size = provider
            .file_size(&entry, CancellationToken::new())
            .await
            .expect("file size");
        let listing = RangeReader::new(
            Arc::clone(&provider) as Arc<dyn FileSystemProvider>,
            entry.clone(),
            size,
            CancellationToken::new(),
        )
        .expect("range reader");
        let stats = listing.stats();
        let entries = tokio::task::spawn_blocking(move || list_remote_archive(listing, ""))
            .await
            .expect("join")
            .expect("list zip on sftp");
        assert_eq!(entries.len(), 2);
        assert!(
            stats.bytes() < 1024 * 1024,
            "listing read {} bytes of a {length} byte archive",
            stats.bytes()
        );

        let content = RangeReader::new(
            provider as Arc<dyn FileSystemProvider>,
            entry,
            size,
            CancellationToken::new(),
        )
        .expect("range reader");
        let content =
            tokio::task::spawn_blocking(move || read_remote_archive(content, "notes.txt", 1024))
                .await
                .expect("join")
                .expect("read zip entry on sftp");
        assert_eq!(content, b"hello sftp zip");
    }
}
