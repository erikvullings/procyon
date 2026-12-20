//! Times a download through `SftpFileSystemProvider` (task 0504 measurements).
//!
//! `cargo run --release -p fm-vfs-sftp --example bench_download -- <port> <private-key-file> <remote-path> [user]`
//!
//! Connects to 127.0.0.1:<port> with the key, trusts whatever host key it presents (this is a
//! benchmark against a throwaway local server), reads the whole file and prints MiB/s.

use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_ssh::{
    InMemoryKnownHostsStore, KnownHostsStore, SshConnectTarget, SshConnectionManager,
    SshConnectionParameters, SshCredential, SshHostKeyPolicy,
};
use fm_vfs::{EntryRef, FileSystemProvider, VfsError};
use fm_vfs_sftp::{SftpFileSystemProvider, SshConnectionResolver};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

const CONNECTION_ID: &str = "22222222-2222-4222-8222-222222222222";

struct Resolver(SshConnectionParameters);

#[async_trait]
impl SshConnectionResolver for Resolver {
    async fn resolve(&self, _connection_id: &str) -> Result<SshConnectionParameters, VfsError> {
        Ok(self.0.clone())
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [port, key_file, remote_path, ..] = args.as_slice() else {
        eprintln!("usage: bench_download <port> <private-key-file> <remote-path> [user]");
        std::process::exit(2);
    };
    let user = args
        .get(3)
        .cloned()
        .unwrap_or_else(|| std::env::var("USER").unwrap_or_default());
    let key = std::fs::read_to_string(key_file).expect("reading the key file");
    let parameters = SshConnectionParameters {
        target: SshConnectTarget {
            host: "127.0.0.1".to_owned(),
            port: port.parse().expect("port"),
            username: user,
        },
        credential: SshCredential::PrivateKey {
            key: key.into(),
            passphrase: None,
        },
        host_key_policy: SshHostKeyPolicy::PromptOnFirstUse,
        keepalive: None,
        jump: None,
    };
    let known_hosts = Arc::new(InMemoryKnownHostsStore::new());
    let manager = Arc::new(SshConnectionManager::new(known_hosts.clone()));
    if let fm_ssh::HostKeyVerification::Unverified { fingerprint } = manager
        .probe_host_key(CONNECTION_ID, &parameters.target)
        .await
        .expect("probing the host key")
    {
        known_hosts
            .accept(CONNECTION_ID, fingerprint)
            .await
            .expect("trusting the benchmark server");
    }
    let provider = SftpFileSystemProvider::new(manager, Arc::new(Resolver(parameters)));
    let entry = EntryRef {
        id: EntryId::new(),
        location: Location::parse(&format!("sftp://{CONNECTION_ID}{remote_path}"))
            .expect("remote path must start with /"),
    };

    let started = Instant::now();
    let mut reader = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .expect("open_read");
    let mut buffer = vec![0_u8; 1024 * 1024];
    let mut total = 0_u64;
    loop {
        let read = reader.read(&mut buffer).await.expect("read");
        if read == 0 {
            break;
        }
        total += read as u64;
    }
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "{:.1} MiB in {seconds:.2} s = {:.1} MiB/s",
        total as f64 / 1_048_576.0,
        total as f64 / 1_048_576.0 / seconds
    );
}
