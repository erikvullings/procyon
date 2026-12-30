use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    CONSERVATIVE_POLL_INTERVAL, ChangeTracking, CopyCommitOptions, DirectoryPage, EntryRef,
    FileSystemProvider, HashAlgorithm, ListOptions, NativeHash, ProviderCapabilities,
    ProviderChangeStream, ProviderReadStream, ProviderWriteStream, RemoveOptions,
    TransferCapabilities, TransferEndpoint, VfsError, WriteOptions,
};
use rustls_platform_verifier::ConfigVerifierExt;
use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    str::FromStr,
    sync::Arc,
    task::{Context, Poll, ready},
};
use suppaftp::{
    Mode, Status,
    list::File,
    tokio::{AsyncFtpStream, AsyncRustlsConnector, AsyncRustlsFtpStream},
    types::FileType,
};
use tokio::{
    io::{AsyncRead, DuplexStream, ReadBuf},
    sync::oneshot,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// `RETR` on a background task, read through a bounded pipe. The pipe closing says nothing about
/// whether the file arrived, so its end is only reported once the server has confirmed the
/// transfer (task 0493): anything else would look like a complete, shorter file.
struct Download {
    data: DuplexStream,
    outcome: Option<oneshot::Receiver<std::io::Result<()>>>,
}

/// Copies one data connection into the pipe and then asks the server whether that was all.
macro_rules! transfer {
    ($stream:expr, $path:expr, $pipe:ident, $opened:ident, $cancellation:ident) => {
        match $stream.retr_as_stream($path).await {
            Ok(mut data) => {
                let _ = $opened.send(Ok(()));
                let copied = tokio::select! {
                    copied = tokio::io::copy(&mut data, &mut $pipe) => copied.map(drop),
                    () = $cancellation.cancelled() => Err(std::io::ErrorKind::Interrupted.into()),
                };
                let finished = data.finish().await.map_err(std::io::Error::other);
                copied.and(finished)
            }
            Err(error) => {
                let _ = $opened.send(Err(map_ftp(error)));
                return;
            }
        }
    };
}

impl Download {
    /// Fails when the server refuses the file; a later failure fails the read.
    async fn start(
        mut client: Client,
        path: String,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        let (mut pipe, data) = tokio::io::duplex(65536);
        let (opened, open_result) = oneshot::channel();
        let (finished, outcome) = oneshot::channel();
        tokio::spawn(async move {
            let result = match &mut client.transport {
                Transport::Plain(stream) => {
                    transfer!(stream, path, pipe, opened, cancellation)
                }
                Transport::Secure(stream) => {
                    transfer!(stream, path, pipe, opened, cancellation)
                }
            };
            // Nobody is left to tell when the reader is gone.
            let _ = finished.send(result);
        });
        open_result.await.map_err(|_| VfsError::Io {
            message: "the FTP download stopped before it started".into(),
        })??;
        Ok(Box::pin(Self {
            data,
            outcome: Some(outcome),
        }))
    }
}

impl AsyncRead for Download {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        ready!(Pin::new(&mut self.data).poll_read(cx, buf))?;
        if buf.filled().len() > before || buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        let Some(outcome) = self.outcome.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        let result = ready!(Pin::new(outcome).poll(cx));
        self.outcome = None;
        Poll::Ready(result.unwrap_or_else(|_| {
            Err(std::io::Error::other(
                "the FTP download stopped unexpectedly",
            ))
        }))
    }
}

/// Resolved connection parameters. The password must never be logged.
#[derive(Clone)]
pub struct FtpConnectionParameters {
    /// Hostname, also used for TLS identity verification.
    pub host: String,
    /// Control port.
    pub port: u16,
    /// Login name.
    pub username: String,
    /// Login password.
    pub password: String,
    /// Whether explicit TLS (`AUTH TLS`) is required.
    pub explicit_tls: bool,
    /// Whether the connection is TLS from the first byte (implicit FTPS, port 990). Takes the
    /// place of `explicit_tls` when both are set.
    pub implicit_tls: bool,
}
/// Resolves an opaque connection id to configuration and credentials.
#[async_trait]
pub trait FtpConnectionResolver: Send + Sync {
    /// Resolve one saved connection.
    async fn resolve(&self, id: &str) -> Result<FtpConnectionParameters, VfsError>;
}
enum Transport {
    Plain(AsyncFtpStream),
    Secure(AsyncRustlsFtpStream),
}

/// What the server said it can do in answer to `FEAT` (RFC 2389). A server that does not know
/// `FEAT` leaves `known` false, and every optional command is then simply tried.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FtpFeatures {
    /// Whether `FEAT` was answered at all.
    known: bool,
    /// `MLST`/`MLSD` machine-readable listings.
    mlst: bool,
    /// `UTF8`.
    utf8: bool,
    /// `MFMT` modification times.
    mfmt: bool,
    /// Algorithms of the `HASH` command (RFC draft), upper case, e.g. `SHA-256`.
    hash: Vec<String>,
    /// Vendor `XSHA256`/`XSHA1`/`XMD5` commands that were advertised.
    vendor_hash: Vec<String>,
}

impl FtpFeatures {
    fn from_feat(listed: &suppaftp::types::Features) -> Self {
        let has = |name: &str| listed.keys().any(|key| key.eq_ignore_ascii_case(name));
        let hash = listed
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("HASH"))
            .and_then(|(_, value)| value.as_deref())
            .map(|algorithms| {
                algorithms
                    .split(';')
                    .map(|algorithm| algorithm.trim().trim_end_matches('*').to_ascii_uppercase())
                    .filter(|algorithm| !algorithm.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let vendor_hash = ["XSHA256", "XSHA1", "XMD5"]
            .into_iter()
            .filter(|name| has(name))
            .map(str::to_owned)
            .collect();
        Self {
            known: true,
            mlst: has("MLST"),
            utf8: has("UTF8"),
            mfmt: has("MFMT"),
            hash,
            vendor_hash,
        }
    }
}

struct Client {
    transport: Transport,
    features: FtpFeatures,
}

impl Client {
    async fn connect(p: &FtpConnectionParameters) -> Result<Self, VfsError> {
        let address = format!("{}:{}", p.host, p.port);
        let transport = if p.explicit_tls || p.implicit_tls {
            let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
            let config =
                tokio_rustls::rustls::ClientConfig::with_platform_verifier().map_err(|error| {
                    VfsError::Io {
                        message: error.to_string(),
                    }
                })?;
            let connector =
                AsyncRustlsConnector::from(tokio_rustls::TlsConnector::from(Arc::new(config)));
            let mut stream = if p.implicit_tls {
                // Implicit FTPS (port 990): the TLS handshake comes before the greeting.
                AsyncRustlsFtpStream::connect_secure_implicit(address, connector, &p.host)
                    .await
                    .map_err(map_ftp)?
            } else {
                AsyncRustlsFtpStream::connect(address)
                    .await
                    .map_err(map_ftp)?
                    .into_secure(connector, &p.host)
                    .await
                    .map_err(map_ftp)?
            };
            stream
                .login(&p.username, &p.password)
                .await
                .map_err(map_ftp)?;
            stream
                .transfer_type(FileType::Binary)
                .await
                .map_err(map_ftp)?;
            stream.set_mode(Mode::Passive);
            Transport::Secure(stream)
        } else {
            let mut stream = AsyncFtpStream::connect(address).await.map_err(map_ftp)?;
            stream
                .login(&p.username, &p.password)
                .await
                .map_err(map_ftp)?;
            // FTP starts in ASCII mode, which rewrites line endings.
            stream
                .transfer_type(FileType::Binary)
                .await
                .map_err(map_ftp)?;
            stream.set_mode(Mode::Passive);
            Transport::Plain(stream)
        };
        let mut client = Self {
            transport,
            features: FtpFeatures::default(),
        };
        client.features = client.discover_features().await;
        if !client.features.known || client.features.utf8 {
            client.enable_utf8().await;
        }
        Ok(client)
    }
    /// `FEAT`; a server that refuses it is treated as knowing nothing.
    async fn discover_features(&mut self) -> FtpFeatures {
        let listed = match &mut self.transport {
            Transport::Plain(c) => c.feat().await,
            Transport::Secure(c) => c.feat().await,
        };
        listed
            .map(|listed| FtpFeatures::from_feat(&listed))
            .unwrap_or_default()
    }
    /// Whether the control connection still answers, before a pooled one is reused.
    async fn is_alive(&mut self) -> bool {
        match &mut self.transport {
            Transport::Plain(c) => c.noop().await,
            Transport::Secure(c) => c.noop().await,
        }
        .is_ok()
    }
    /// `MLST` (RFC 3659): the facts of one entry, as an `MLSD` line. `Ok(None)` when the server
    /// has no `MLST` or does not know this path.
    async fn mlst(&mut self, path: &str) -> Result<Option<String>, VfsError> {
        if self.features.known && !self.features.mlst {
            return Ok(None);
        }
        let line = match &mut self.transport {
            Transport::Plain(c) => c.mlst(Some(path)).await,
            Transport::Secure(c) => c.mlst(Some(path)).await,
        };
        match line {
            Ok(line) => Ok(Some(line)),
            Err(suppaftp::FtpError::UnexpectedResponse(_) | suppaftp::FtpError::BadResponse) => {
                Ok(None)
            }
            Err(error) => Err(map_ftp(error)),
        }
    }
    /// A hash the server computed for `path` (task 0508): `HASH` with the strongest algorithm it
    /// offers, else a vendor `XSHA256`/`XSHA1`/`XMD5`. `Ok(None)` when it has neither.
    async fn hash(&mut self, path: &str) -> Result<Option<NativeHash>, VfsError> {
        const HASH_ALGORITHMS: [(&str, HashAlgorithm); 3] = [
            ("SHA-256", HashAlgorithm::Sha256),
            ("SHA-1", HashAlgorithm::Sha1),
            ("MD5", HashAlgorithm::Md5),
        ];
        const VENDOR: [(&str, HashAlgorithm); 3] = [
            ("XSHA256", HashAlgorithm::Sha256),
            ("XSHA1", HashAlgorithm::Sha1),
            ("XMD5", HashAlgorithm::Md5),
        ];
        let features = self.features.clone();
        if let Some((name, algorithm)) = HASH_ALGORITHMS
            .into_iter()
            .find(|(name, _)| features.hash.iter().any(|offered| offered == name))
        {
            self.command(&format!("OPTS HASH {name}"), &[Status::CommandOk])
                .await?;
            let reply = self
                .command(&format!("HASH {path}"), &[Status::File])
                .await?;
            // `213 SHA-256 0-5 <hex> name`
            let hex = reply.split_whitespace().nth(3);
            return Ok(hex
                .and_then(fm_vfs::decode_hex)
                .map(|value| NativeHash { algorithm, value }));
        }
        if let Some((name, algorithm)) = VENDOR
            .into_iter()
            .find(|(name, _)| features.vendor_hash.iter().any(|offered| offered == name))
        {
            let reply = self
                .command(&format!("{name} {path}"), &[Status::RequestedFileActionOk])
                .await?;
            return Ok(reply
                .split_whitespace()
                .next()
                .and_then(fm_vfs::decode_hex)
                .map(|value| NativeHash { algorithm, value }));
        }
        Ok(None)
    }
    /// One command, answered by one of `expected`; the reply text after the status code.
    async fn command(&mut self, command: &str, expected: &[Status]) -> Result<String, VfsError> {
        let reply = match &mut self.transport {
            Transport::Plain(c) => c.custom_command(command, expected).await,
            Transport::Secure(c) => c.custom_command(command, expected).await,
        }
        .map_err(map_ftp)?;
        Ok(String::from_utf8_lossy(&reply.body).trim().to_owned())
    }
    async fn list(&mut self, p: &str) -> Result<Vec<String>, VfsError> {
        match &mut self.transport {
            Transport::Plain(c) => c.list(Some(p)).await,
            Transport::Secure(c) => c.list(Some(p)).await,
        }
        .map_err(map_ftp)
    }
    /// `MLSD` (RFC 3659): exact sizes, UTC times to the second and unambiguous names. The reply
    /// lists the folder itself (`cdir`) and its parent (`pdir`) too; those are dropped. `Ok(None)`
    /// when the server does not know the command, so the caller lists with `LIST`.
    async fn mlsd(&mut self, p: &str) -> Result<Option<Vec<String>>, VfsError> {
        let lines = match &mut self.transport {
            Transport::Plain(c) => c.mlsd(Some(p)).await,
            Transport::Secure(c) => c.mlsd(Some(p)).await,
        };
        match lines {
            Ok(lines) => Ok(Some(
                lines
                    .into_iter()
                    .filter(|line| !is_directory_self_reference(line))
                    .collect(),
            )),
            Err(suppaftp::FtpError::UnexpectedResponse(response))
                if matches!(
                    response.status,
                    Status::BadCommand
                        | Status::BadArguments
                        | Status::NotImplemented
                        | Status::NotImplementedParameter
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(map_ftp(error)),
        }
    }
    /// `OPTS UTF8 ON`, so names outside ASCII travel as UTF-8. Servers that already speak UTF-8,
    /// or do not know the option, are left as they are.
    async fn enable_utf8(&mut self) {
        let command = "OPTS UTF8 ON";
        let _ = match &mut self.transport {
            Transport::Plain(c) => c.custom_command(command, &[Status::CommandOk]).await,
            Transport::Secure(c) => c.custom_command(command, &[Status::CommandOk]).await,
        };
    }
    async fn mkdir(&mut self, p: &str) -> Result<(), VfsError> {
        match &mut self.transport {
            Transport::Plain(c) => c.mkdir(p).await,
            Transport::Secure(c) => c.mkdir(p).await,
        }
        .map_err(map_ftp)
    }
    async fn rename(&mut self, a: &str, b: &str) -> Result<(), VfsError> {
        match &mut self.transport {
            Transport::Plain(c) => c.rename(a, b).await,
            Transport::Secure(c) => c.rename(a, b).await,
        }
        .map_err(map_ftp)
    }
    /// `MFMT` (RFC 3659 draft): sets the modification time in UTC. `Ok(false)` when the server
    /// does not know the command.
    async fn set_modified(&mut self, path: &str, seconds: i64) -> Result<bool, VfsError> {
        let Some(at) = chrono::DateTime::from_timestamp(seconds, 0) else {
            return Ok(false);
        };
        let command = format!("MFMT {} {path}", at.format("%Y%m%d%H%M%S"));
        let reply = match &mut self.transport {
            Transport::Plain(c) => c.custom_command(&command, &[Status::File]).await,
            Transport::Secure(c) => c.custom_command(&command, &[Status::File]).await,
        };
        match reply {
            Ok(_) => Ok(true),
            // 500/501/502/504: the command is not implemented here.
            Err(suppaftp::FtpError::UnexpectedResponse(response))
                if matches!(
                    response.status,
                    Status::BadCommand
                        | Status::BadArguments
                        | Status::NotImplemented
                        | Status::NotImplementedParameter
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(map_ftp(error)),
        }
    }
    async fn rm(&mut self, p: &str) -> Result<(), VfsError> {
        match &mut self.transport {
            Transport::Plain(c) => c.rm(p).await,
            Transport::Secure(c) => c.rm(p).await,
        }
        .map_err(map_ftp)
    }
    async fn rmdir(&mut self, p: &str) -> Result<(), VfsError> {
        match &mut self.transport {
            Transport::Plain(c) => c.rmdir(p).await,
            Transport::Secure(c) => c.rmdir(p).await,
        }
        .map_err(map_ftp)
    }
    async fn size(&mut self, p: &str) -> Result<u64, VfsError> {
        match &mut self.transport {
            Transport::Plain(c) => c.size(p).await,
            Transport::Secure(c) => c.size(p).await,
        }
        .map(|v| v as u64)
        .map_err(map_ftp)
    }
}
/// Idle control connections kept per saved connection (task 0508).
const POOL_SIZE: usize = 2;
/// How long an idle control connection is kept before it is dropped instead of reused.
const POOL_IDLE: std::time::Duration = std::time::Duration::from_secs(30);

/// What makes two parameter sets the same server and login, so a pooled connection is only ever
/// reused for the connection it was opened for.
#[derive(Clone, PartialEq, Eq, Hash)]
struct PoolKey {
    id: String,
    host: String,
    port: u16,
    username: String,
    tls: (bool, bool),
}

impl PoolKey {
    fn new(id: &str, p: &FtpConnectionParameters) -> Self {
        Self {
            id: id.to_owned(),
            host: p.host.clone(),
            port: p.port,
            username: p.username.clone(),
            tls: (p.explicit_tls, p.implicit_tls),
        }
    }
}

/// A control connection on loan from the pool. Give it back with [`FtpFileSystemProvider::release`]
/// after a command-style call that left the connection in step; drop it otherwise.
struct Lease {
    client: Client,
    key: PoolKey,
}

impl std::ops::Deref for Lease {
    type Target = Client;
    fn deref(&self) -> &Client {
        &self.client
    }
}

impl std::ops::DerefMut for Lease {
    fn deref_mut(&mut self) -> &mut Client {
        &mut self.client
    }
}

/// VFS provider for passive FTP, explicit FTPS and implicit FTPS.
pub struct FtpFileSystemProvider {
    resolver: Arc<dyn FtpConnectionResolver>,
    /// Connections whose server refused `MLSD`, so later listings go straight to `LIST`.
    without_mlsd: std::sync::Mutex<std::collections::HashSet<String>>,
    /// Idle control connections, so a run of listings and stats logs in once.
    idle: std::sync::Mutex<std::collections::HashMap<PoolKey, Vec<(Client, std::time::Instant)>>>,
}
impl FtpFileSystemProvider {
    /// Creates a provider.
    #[must_use]
    pub fn new(resolver: Arc<dyn FtpConnectionResolver>) -> Self {
        Self {
            resolver,
            without_mlsd: std::sync::Mutex::default(),
            idle: std::sync::Mutex::default(),
        }
    }
    /// Verifies transport security and login without retaining a session.
    pub async fn verify_connectivity(p: &FtpConnectionParameters) -> Result<(), VfsError> {
        Client::connect(p).await.map(|_| ())
    }
    /// A logged-in control connection: an idle one that still answers, else a new one.
    async fn lease(&self, p: &Parsed) -> Result<Lease, VfsError> {
        let resolved = self.resolver.resolve(&p.id).await?;
        if (resolved.explicit_tls || resolved.implicit_tls) != p.secure {
            return Err(invalid(&p.uri));
        }
        let key = PoolKey::new(&p.id, &resolved);
        loop {
            let candidate = {
                let mut idle = self.idle.lock().unwrap_or_else(|error| error.into_inner());
                idle.get_mut(&key).and_then(Vec::pop)
            };
            let Some((mut client, since)) = candidate else {
                break;
            };
            if since.elapsed() < POOL_IDLE && client.is_alive().await {
                return Ok(Lease { client, key });
            }
        }
        Ok(Lease {
            client: Client::connect(&resolved).await?,
            key,
        })
    }
    /// Gives a connection back after a call that left it in step.
    fn release(&self, lease: Lease) {
        let Lease { client, key } = lease;
        let mut idle = self.idle.lock().unwrap_or_else(|error| error.into_inner());
        let slot = idle.entry(key).or_default();
        slot.retain(|(_, since)| since.elapsed() < POOL_IDLE);
        if slot.len() < POOL_SIZE {
            slot.push((client, std::time::Instant::now()));
        }
    }
    /// A connection of its own, for a transfer that keeps it for as long as the data flows.
    async fn client(&self, p: &Parsed) -> Result<Client, VfsError> {
        Ok(self.lease(p).await?.client)
    }
    /// The listing of a folder as lines `File` parses: `MLSD` when the server has it, else `LIST`.
    async fn list_lines(&self, p: &Parsed) -> Result<Vec<String>, VfsError> {
        let mut client = self.lease(p).await?;
        let known_missing = self
            .without_mlsd
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains(&p.id)
            || (client.features.known && !client.features.mlst);
        if !known_missing {
            if let Some(lines) = client.mlsd(&p.path).await? {
                self.release(client);
                return Ok(lines);
            }
            self.without_mlsd
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(p.id.clone());
        }
        let lines = client.list(&p.path).await?;
        self.release(client);
        Ok(lines)
    }
    /// Starts the background `STOR` (or `APPE`, when `append`) behind a writer. The writer's
    /// `shutdown` waits for the server's verdict, so a refused or truncated upload fails the
    /// copy instead of being noticed only when the temporary is published.
    async fn spawn_upload(
        &self,
        p: Parsed,
        append: bool,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        let mut client = self.client(&p).await?;
        let (writer, mut rx, completion) = fm_vfs::upload_pipe(65536);
        tokio::spawn(async move {
            macro_rules! upload {
                ($ftp:expr) => {{
                    let opened = if append {
                        $ftp.append_with_stream(&p.path).await
                    } else {
                        $ftp.put_with_stream(&p.path).await
                    };
                    match opened {
                        Err(error) => Err(map_ftp(error)),
                        Ok(mut data) => {
                            let copied = tokio::select! {
                                r = tokio::io::copy(&mut rx, &mut data) => r.map(|_| ()).map_err(|error| VfsError::Io { message: error.to_string() }),
                                () = cancellation.cancelled() => Err(VfsError::Cancelled),
                            };
                            // The data connection must be closed and the final reply read
                            // whatever happened, or the control connection is left desynchronised.
                            let finalized = data.finish().await.map_err(map_ftp);
                            copied.and(finalized)
                        }
                    }
                }};
            }
            let result = match &mut client.transport {
                Transport::Plain(ftp) => upload!(ftp),
                Transport::Secure(ftp) => upload!(ftp),
            };
            completion.finish(result);
        });
        Ok(writer)
    }
}
#[async_trait]
impl FileSystemProvider for FtpFileSystemProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("ftp")
    }
    fn schemes(&self) -> &'static [&'static str] {
        &["ftp", "ftps"]
    }
    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        fm_vfs::validate_connection_location(location, "ftp", self.schemes(), false)
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::LIST
            | ProviderCapabilities::READ
            | ProviderCapabilities::WRITE
            | ProviderCapabilities::CREATE_DIRECTORY
            | ProviderCapabilities::RENAME
            | ProviderCapabilities::MOVE
            | ProviderCapabilities::DELETE
    }
    /// Task 0108. The endpoint identifies the concrete connection — its id
    /// *and* its transport security, because `ftp://<id>/` and
    /// `ftps://<id>/` are rejected against each other by
    /// [`FtpFileSystemProvider::client`] and so are never one backend.
    ///
    /// `server_side_move` is `true` (`RNFR`/`RNTO` within one connection).
    /// FTP has no server-side copy. `REST`-based resumption and offset
    /// reads/writes are not implemented here, so they stay `false` rather than
    /// tempting the planner into a fast path this provider cannot honour.
    fn transfer_capabilities(&self, l: &Location) -> Result<TransferCapabilities, VfsError> {
        let p = Parsed::parse(l)?;
        let scheme = if p.secure { "ftps" } else { "ftp" };
        Ok(TransferCapabilities {
            endpoint: TransferEndpoint::new(format!("{scheme}:{}", p.id)),
            server_side_copy: false,
            server_side_move: true,
            sized_upload: false,
            resumable_download: false,
            random_read: false,
            // `APPE` continues a proven partial (task 0317); reads restart from the start.
            random_write: true,
            tuning: fm_vfs::StreamTuning::HTTP_LIKE,
        })
    }
    /// FTP/FTPS has no native change-notification mechanism (task 0106
    /// deliberately does not fake `WATCH`); `fm-application`'s directory
    /// service instead polls `list` conservatively (task 0109).
    fn change_tracking(&self) -> ChangeTracking {
        ChangeTracking::Poll {
            interval: CONSERVATIVE_POLL_INTERVAL,
        }
    }
    async fn list(
        &self,
        l: &Location,
        o: ListOptions,
        c: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        cancelled(&c)?;
        if o.page_size == 0 {
            return Err(invalid(&l.uri));
        }
        let p = Parsed::parse(l)?;
        let lines = self.list_lines(&p).await?;
        cancelled(&c)?;
        let offset = o
            .continuation_token
            .as_deref()
            .unwrap_or("0")
            .parse::<usize>()
            .map_err(|_| invalid(&l.uri))?;
        let files = lines
            .iter()
            .filter_map(|v| File::from_str(v).ok())
            .collect::<Vec<_>>();
        let entries = files
            .iter()
            .skip(offset)
            .take(o.page_size)
            .map(|f| Ok(summary(l.join(f.name()).map_err(|_| invalid(&l.uri))?, f)))
            .collect::<Result<Vec<_>, VfsError>>()?;
        let next = offset + entries.len();
        let has_more = next < files.len();
        Ok(DirectoryPage {
            entries,
            total_known_entries: Some(files.len() as u64),
            has_more,
            continuation_token: has_more.then(|| next.to_string()),
        })
    }
    async fn metadata(
        &self,
        e: &EntryRef,
        c: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        cancelled(&c)?;
        Ok(EntryMetadata {
            entry_id: e.id,
            permissions: None,
            ownership: None,
            extended_attributes: BTreeMap::new(),
            checksums: BTreeMap::new(),
            image_dimensions: None,
            media: None,
            archive: None,
            plugin_fields: BTreeMap::new(),
        })
    }
    async fn inspect(&self, e: &EntryRef, c: CancellationToken) -> Result<EntrySummary, VfsError> {
        // `MLST` answers for one entry; a server without it is asked for the whole folder.
        if let Ok(p) = Parsed::parse(&e.location) {
            let mut client = self.lease(&p).await?;
            if let Some(line) = client.mlst(&p.path).await? {
                self.release(client);
                if let Ok(file) = File::from_str(&line) {
                    return Ok(summary(e.location.clone(), &file));
                }
            }
        }
        let parent = e
            .location
            .parent()
            .map_err(|_| invalid(&e.location.uri))?
            .ok_or_else(|| invalid(&e.location.uri))?;
        let name = e.location.name().map_err(|_| invalid(&e.location.uri))?;
        self.list(&parent, ListOptions::default(), c)
            .await?
            .entries
            .into_iter()
            .find(|v| v.name == name)
            .ok_or_else(|| VfsError::NotFound {
                location: e.location.uri.clone(),
            })
    }
    fn native_hash_algorithms(&self) -> &'static [HashAlgorithm] {
        &[
            HashAlgorithm::Sha256,
            HashAlgorithm::Sha1,
            HashAlgorithm::Md5,
        ]
    }
    /// The hash the server itself computes (`HASH`, `XSHA256`...) so a verified copy need not read
    /// the file back; `Ok(None)` for a server without either (task 0508).
    async fn native_hash(
        &self,
        file: &Location,
        c: CancellationToken,
    ) -> Result<Option<NativeHash>, VfsError> {
        cancelled(&c)?;
        let p = Parsed::parse(file)?;
        let mut client = self.lease(&p).await?;
        let hash = client.hash(&p.path).await?;
        self.release(client);
        Ok(hash)
    }
    async fn file_size(&self, e: &EntryRef, c: CancellationToken) -> Result<u64, VfsError> {
        cancelled(&c)?;
        let p = Parsed::parse(&e.location)?;
        let mut client = self.lease(&p).await?;
        let size = client.size(&p.path).await?;
        self.release(client);
        Ok(size)
    }
    async fn create_directory(
        &self,
        l: &Location,
        n: &str,
        c: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&c)?;
        let d = l.join(n).map_err(|_| invalid(&l.uri))?;
        let p = Parsed::parse(&d)?;
        let mut client = self.lease(&p).await?;
        client.mkdir(&p.path).await?;
        self.release(client);
        Ok(entry(d))
    }
    async fn rename(
        &self,
        s: &EntryRef,
        d: &Location,
        c: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&c)?;
        let a = Parsed::parse(&s.location)?;
        let b = Parsed::parse(d)?;
        if a.id != b.id || a.secure != b.secure {
            return Err(invalid(&d.uri));
        }
        let mut client = self.lease(&a).await?;
        client.rename(&a.path, &b.path).await?;
        self.release(client);
        Ok(entry(d.clone()))
    }
    async fn set_modified_time(
        &self,
        e: &EntryRef,
        modified_unix_seconds: i64,
        c: CancellationToken,
    ) -> Result<(), VfsError> {
        cancelled(&c)?;
        let p = Parsed::parse(&e.location)?;
        let mut client = self.lease(&p).await?;
        let set = client.set_modified(&p.path, modified_unix_seconds).await?;
        self.release(client);
        if set {
            Ok(())
        } else {
            Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::SET_TIMESTAMPS,
            })
        }
    }
    async fn remove(
        &self,
        e: &EntryRef,
        o: RemoveOptions,
        c: CancellationToken,
    ) -> Result<(), VfsError> {
        cancelled(&c)?;
        if o.use_trash {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::DELETE,
            });
        }
        let p = Parsed::parse(&e.location)?;
        let mut client = self.lease(&p).await?;
        let removed = if client.rm(&p.path).await.is_ok() {
            Ok(())
        } else {
            client.rmdir(&p.path).await
        };
        if removed.is_ok() {
            self.release(client);
        }
        removed
    }
    async fn open_read(
        &self,
        e: &EntryRef,
        c: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        cancelled(&c)?;
        let p = Parsed::parse(&e.location)?;
        let client = self.client(&p).await?;
        Download::start(client, p.path, c).await
    }
    async fn open_write(
        &self,
        d: &Location,
        o: WriteOptions,
        c: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        cancelled(&c)?;
        if !o.overwrite
            && self
                .inspect(&entry(d.clone()), CancellationToken::new())
                .await
                .is_ok()
        {
            return Err(VfsError::AlreadyExists {
                location: d.uri.clone(),
            });
        }
        let p = Parsed::parse(d)?;
        self.spawn_upload(p, false, c).await
    }
    /// Continues an interrupted upload with `APPE` (task 0317). The partial must already hold
    /// exactly `offset` bytes (a shorter one leaves a hole, a longer one a stale tail); the
    /// caller has proven those bytes against the source.
    async fn open_write_at(
        &self,
        partial: &Location,
        offset: u64,
        c: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        cancelled(&c)?;
        let summary = self
            .inspect(&entry(partial.clone()), CancellationToken::new())
            .await?;
        if summary.size != Some(offset) {
            return Err(VfsError::Io {
                message: format!(
                    "the partial upload holds {:?} bytes, not the {offset} to resume from",
                    summary.size
                ),
            });
        }
        let p = Parsed::parse(partial)?;
        self.spawn_upload(p, true, c).await
    }
    async fn commit_copy(
        &self,
        _: &EntryRef,
        t: &Location,
        d: &Location,
        o: CopyCommitOptions,
        c: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        if !o.overwrite
            && self
                .inspect(&entry(d.clone()), CancellationToken::new())
                .await
                .is_ok()
        {
            return Err(VfsError::AlreadyExists {
                location: d.uri.clone(),
            });
        }
        self.rename(&entry(t.clone()), d, c).await
    }
    /// Discarding a temporary that was never created must succeed: the
    /// operation engine calls this on every cancellation and failure path,
    /// including ones that abort before `STOR` ever ran, and turning a
    /// missing temporary into an error would fail the *cleanup* of an
    /// already-cancelled operation (task 0108). Matches the local and SFTP
    /// providers, which both already swallow `NotFound` here.
    async fn discard_copy(&self, t: &Location, c: CancellationToken) -> Result<(), VfsError> {
        match self
            .remove(&entry(t.clone()), RemoveOptions::default(), c)
            .await
        {
            Ok(()) | Err(VfsError::NotFound { .. }) => Ok(()),
            Err(other) => Err(other),
        }
    }
    async fn same_filesystem(
        &self,
        s: &EntryRef,
        d: &Location,
        c: CancellationToken,
    ) -> Result<bool, VfsError> {
        cancelled(&c)?;
        let a = Parsed::parse(&s.location)?;
        let b = Parsed::parse(d)?;
        Ok(a.id == b.id && a.secure == b.secure)
    }
    async fn watch(
        &self,
        _: &Location,
        _: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WATCH,
        })
    }
}
struct Parsed {
    id: String,
    path: String,
    secure: bool,
    uri: String,
}
impl Parsed {
    fn parse(l: &Location) -> Result<Self, VfsError> {
        if l.provider_id.as_str() != "ftp" {
            return Err(invalid(&l.uri));
        }
        let (secure, rest) = if let Some(v) = l.uri.strip_prefix("ftps://") {
            (true, v)
        } else if let Some(v) = l.uri.strip_prefix("ftp://") {
            (false, v)
        } else {
            return Err(invalid(&l.uri));
        };
        let (id, path) = rest.split_once('/').ok_or_else(|| invalid(&l.uri))?;
        uuid::Uuid::parse_str(id).map_err(|_| invalid(&l.uri))?;
        // A location holds its path percent-encoded; the server is given the real names, so a
        // file called `my file é.txt` is found (task 0508).
        let path = percent_encoding::percent_decode_str(path)
            .decode_utf8()
            .map_err(|_| invalid(&l.uri))?;
        Ok(Self {
            id: id.to_owned(),
            path: format!("/{path}"),
            secure,
            uri: l.uri.clone(),
        })
    }
}
fn cancelled(c: &CancellationToken) -> Result<(), VfsError> {
    if c.is_cancelled() {
        Err(VfsError::Cancelled)
    } else {
        Ok(())
    }
}
fn invalid(v: &str) -> VfsError {
    VfsError::InvalidLocation {
        location: v.to_owned(),
    }
}
/// Whether an `MLSD` line describes the listed folder (`cdir`) or its parent (`pdir`).
fn is_directory_self_reference(line: &str) -> bool {
    let facts = line
        .split(' ')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    facts
        .split(';')
        .any(|fact| fact == "type=cdir" || fact == "type=pdir")
}
fn map_ftp(e: suppaftp::FtpError) -> VfsError {
    let m = e.to_string();
    if m.contains("550") {
        VfsError::NotFound {
            location: "remote FTP path".to_owned(),
        }
    } else if m.contains("530") {
        VfsError::PermissionDenied {
            location: "FTP connection".to_owned(),
        }
    } else {
        VfsError::Io { message: m }
    }
}
fn entry(location: Location) -> EntryRef {
    EntryRef {
        id: entry_id_for(&location),
        location,
    }
}
fn entry_id_for(location: &Location) -> EntryId {
    EntryId::from(Uuid::new_v5(&Uuid::NAMESPACE_URL, location.uri.as_bytes()))
}
fn summary(location: Location, f: &File) -> EntrySummary {
    let name = f.name().to_owned();
    let kind = if f.is_directory() {
        EntryKind::Directory
    } else if f.is_symlink() {
        EntryKind::Symlink
    } else {
        EntryKind::File
    };
    EntrySummary {
        id: entry_id_for(&location),
        location,
        name: name.clone(),
        kind,
        size: (kind == EntryKind::File).then(|| f.size() as u64),
        modified_at: Some(f.modified().into()),
        created_at: None,
        hidden: name.starts_with('.'),
        read_only: false,
        extension: std::path::Path::new(&name)
            .extension()
            .and_then(|v| v.to_str())
            .map(str::to_owned),
        mime_type: None,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    }
}
