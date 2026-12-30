//! Task 0493 benchmark: how fast bytes move to and from a server that is 0, 30 and 100 ms away
//! (round trip), through the pipeline and through the loop it replaced. Run by hand and read the
//! output:
//!
//! `cargo nextest run --release -p fm-application --lib transfer_benchmark \
//!   --run-ignored only --no-capture`
//!
//! "before" reads one 128 KiB block, writes it, then reads the next; "after" is [`pump`] with the
//! two providers' tuning. Same providers, same open and close: the difference is the pipeline
//! alone. An untimed copy first opens both providers' connections. The rest of a copy (stat, temporary file, commit) is not measured.
//!
//! - `BENCH_BYTES`: file size (default 16 MiB).
//! - `BENCH_ROUND_TRIPS_MS`: comma-separated round trips (default `0,30,100`), added by a delaying
//!   TCP proxy.
//! - `BENCH_DIRECT`: no proxy. The delay comes from outside (`tc netem` on Linux, see
//!   `.github/workflows/benchmark-transfers.yml`) and `BENCH_ROUND_TRIPS_MS` only labels it.

use std::fs;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_operations::PauseToken;
use fm_ssh::fixture::{FIXTURE_PASSWORD, FIXTURE_USERNAME, SshFixture};
use fm_ssh::{
    InMemoryKnownHostsStore, KnownHostsStore, SshConnectTarget, SshConnectionManager,
    SshConnectionParameters, SshCredential, SshHostKeyPolicy,
};
use fm_vfs::{
    EntryRef, FileSystemProvider, ProviderReadStream, ProviderWriteStream, VfsError, WriteOptions,
};
use fm_vfs_local::LocalFileSystemProvider;
use fm_vfs_s3::fixture::{
    FIXTURE_ACCESS_KEY_ID, FIXTURE_BUCKET, FIXTURE_REGION, FIXTURE_SECRET_ACCESS_KEY, S3Fixture,
};
use fm_vfs_s3::{S3ConnectionParameters, S3ConnectionResolver, S3FileSystemProvider};
use fm_vfs_sftp::{SftpFileSystemProvider, SshConnectionResolver};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, tcp};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::super::stream_pipeline::pump;

const BASELINE_BLOCK: usize = 128 * 1024;
const CONNECTION_ID: &str = "11111111-1111-4111-8111-111111111111";

async fn forward(mut from: tcp::OwnedReadHalf, mut to: tcp::OwnedWriteHalf, one_way: Duration) {
    let (queue, mut delayed) = mpsc::unbounded_channel::<(tokio::time::Instant, Vec<u8>)>();
    let writer = tokio::spawn(async move {
        while let Some((due, bytes)) = delayed.recv().await {
            tokio::time::sleep_until(due).await;
            if to.write_all(&bytes).await.is_err() {
                break;
            }
        }
        let _ = to.shutdown().await;
    });
    let mut buffer = vec![0_u8; 64 * 1024];
    while let Ok(read) = from.read(&mut buffer).await {
        if read == 0
            || queue
                .send((
                    tokio::time::Instant::now() + one_way,
                    buffer[..read].to_vec(),
                ))
                .is_err()
        {
            break;
        }
    }
    drop(queue);
    let _ = writer.await;
}

/// A TCP proxy in front of `target` that holds every chunk for `one_way` in each direction.
async fn delaying_proxy(target: SocketAddr, one_way: Duration) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("proxy binds");
    let address = listener.local_addr().expect("proxy address");
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let Ok(server) = TcpStream::connect(target).await else {
                continue;
            };
            let (client_read, client_write) = client.into_split();
            let (server_read, server_write) = server.into_split();
            tokio::spawn(forward(client_read, server_write, one_way));
            tokio::spawn(forward(server_read, client_write, one_way));
        }
    });
    address
}

async fn reach(target: SocketAddr, round_trip: Duration) -> SocketAddr {
    if std::env::var_os("BENCH_DIRECT").is_some() {
        target
    } else {
        delaying_proxy(target, round_trip / 2).await
    }
}

struct SshAt(SocketAddr);

#[async_trait]
impl SshConnectionResolver for SshAt {
    async fn resolve(&self, _connection_id: &str) -> Result<SshConnectionParameters, VfsError> {
        Ok(SshConnectionParameters {
            target: SshConnectTarget {
                host: self.0.ip().to_string(),
                port: self.0.port(),
                username: FIXTURE_USERNAME.to_owned(),
            },
            credential: SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
            host_key_policy: SshHostKeyPolicy::PromptOnFirstUse,
            keepalive: None,
            jump: None,
        })
    }
}

struct S3At(String);

#[async_trait]
impl S3ConnectionResolver for S3At {
    async fn resolve(&self, _connection_id: &str) -> Result<S3ConnectionParameters, VfsError> {
        Ok(S3ConnectionParameters {
            endpoint: Some(self.0.clone()),
            region: FIXTURE_REGION.to_owned(),
            bucket: FIXTURE_BUCKET.to_owned(),
            access_key_id: FIXTURE_ACCESS_KEY_ID.to_owned(),
            secret_access_key: FIXTURE_SECRET_ACCESS_KEY.to_owned(),
        })
    }
}

/// One side of a copy.
#[derive(Clone, Copy)]
struct End<'a> {
    provider: &'a dyn FileSystemProvider,
    location: &'a Location,
}

impl End<'_> {
    async fn reader(self) -> ProviderReadStream {
        let entry = EntryRef {
            id: EntryId::from(uuid::Uuid::new_v4()),
            location: self.location.clone(),
        };
        self.provider
            .open_read(&entry, CancellationToken::new())
            .await
            .expect("open_read")
    }

    async fn writer(self) -> ProviderWriteStream {
        let options = WriteOptions {
            overwrite: true,
            ..Default::default()
        };
        self.provider
            .open_write(self.location, options, CancellationToken::new())
            .await
            .expect("open_write")
    }
}

/// The loop `stream_pipeline` replaced: one block read, written, then the next one.
async fn sequential(from: End<'_>, to: End<'_>) -> Duration {
    let started = Instant::now();
    let mut reader = from.reader().await;
    let mut writer = to.writer().await;
    let mut buffer = vec![0_u8; BASELINE_BLOCK];
    loop {
        let read = reader.read(&mut buffer).await.expect("read");
        if read == 0 {
            break;
        }
        writer.write_all(&buffer[..read]).await.expect("write");
    }
    writer.shutdown().await.expect("shutdown");
    started.elapsed()
}

async fn pipelined(from: End<'_>, to: End<'_>) -> Duration {
    let tuning = |end: End<'_>| {
        end.provider
            .transfer_capabilities(end.location)
            .expect("capabilities")
            .tuning
    };
    let started = Instant::now();
    let mut reader = from.reader().await;
    let mut writer = to.writer().await;
    pump(
        &mut reader,
        &mut writer,
        tuning(from).combine(tuning(to)),
        &PauseToken::default(),
        &CancellationToken::new(),
        &|_: u64| {},
        None,
    )
    .await
    .expect("pipelined copy");
    writer.shutdown().await.expect("shutdown");
    started.elapsed()
}

async fn compare(round_trip: Duration, direction: &str, size: usize, from: End<'_>, to: End<'_>) {
    // One untimed copy, so neither side of the comparison pays for dialling and signing in.
    let _ = pipelined(from, to).await;
    let before = sequential(from, to).await;
    let after = pipelined(from, to).await;
    let rate = |elapsed: Duration| size as f64 / 1_048_576.0 / elapsed.as_secs_f64();
    eprintln!(
        "round trip {:>3} ms, {direction:<13}: before {:>7.1} MiB/s, after {:>7.1} MiB/s ({:.1}x)",
        round_trip.as_millis(),
        rate(before),
        rate(after),
        before.as_secs_f64() / after.as_secs_f64()
    );
}

fn local(path: &Path) -> Location {
    Location::from_native_path(path).expect("local location")
}

async fn sftp(root: &Path, size: usize, round_trip: Duration) {
    let fixture = SshFixture::start().await;
    let address = reach(fixture.addr, round_trip).await;
    let known_hosts = Arc::new(InMemoryKnownHostsStore::new());
    known_hosts
        .accept(CONNECTION_ID, fixture.host_key_fingerprint.clone())
        .await
        .expect("trust");
    let remote = SftpFileSystemProvider::new(
        Arc::new(SshConnectionManager::new(known_hosts)),
        Arc::new(SshAt(address)),
    );
    let disk = LocalFileSystemProvider::new();
    fs::write(fixture.path("big.bin"), vec![0x5A; size]).expect("remote source");
    let location = |name: &str| {
        Location::parse(&format!("sftp://{CONNECTION_ID}/{name}")).expect("sftp location")
    };
    let downloaded = local(&root.join("down.bin"));
    compare(
        round_trip,
        "SFTP -> local",
        size,
        End {
            provider: &remote,
            location: &location("big.bin"),
        },
        End {
            provider: &disk,
            location: &downloaded,
        },
    )
    .await;
    compare(
        round_trip,
        "local -> SFTP",
        size,
        End {
            provider: &disk,
            location: &downloaded,
        },
        End {
            provider: &remote,
            location: &location("up.bin"),
        },
    )
    .await;
}

async fn s3(root: &Path, size: usize, round_trip: Duration) {
    let fixture = S3Fixture::start().await;
    let target: SocketAddr = fixture
        .endpoint
        .trim_start_matches("http://")
        .parse()
        .expect("fixture address");
    let endpoint = format!("http://{}", reach(target, round_trip).await);
    let remote = S3FileSystemProvider::new(Arc::new(S3At(endpoint)));
    let disk = LocalFileSystemProvider::new();
    let source = root.join("s3.bin");
    fs::write(&source, vec![0x5A; size]).expect("local source");
    compare(
        round_trip,
        "local -> S3",
        size,
        End {
            provider: &disk,
            location: &local(&source),
        },
        End {
            provider: &remote,
            location: &Location::parse(&format!("s3://{CONNECTION_ID}/up.bin"))
                .expect("s3 location"),
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "benchmark: run by hand"]
async fn transfer_speed_over_latency() {
    let size: usize = std::env::var("BENCH_BYTES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(16 * 1024 * 1024);
    let round_trips: Vec<u64> = std::env::var("BENCH_ROUND_TRIPS_MS")
        .unwrap_or_else(|_| "0,30,100".to_owned())
        .split(',')
        .map(|value| value.trim().parse().expect("a round trip in milliseconds"))
        .collect();
    for round_trip in round_trips.into_iter().map(Duration::from_millis) {
        let root = tempfile::tempdir().expect("temporary root");
        sftp(root.path(), size, round_trip).await;
        s3(root.path(), size, round_trip).await;
    }
}
