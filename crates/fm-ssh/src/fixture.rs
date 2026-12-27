//! An in-process SSH + SFTP server for tests (task 0104, spec §18 "SFTP").
//!
//! ## Fixture choice
//!
//! Two hermetic options were viable: (a) an in-process `russh`/`russh-sftp`
//! server, or (b) spawning the system `sshd`/`sftp-server` against a
//! generated throwaway config. This module implements (a) because:
//!
//! - it needs no external process, privileged config file, or `sshd`
//!   available on the host, so it works identically in a sandboxed CI
//!   environment or a contributor's machine without local SSH tooling setup;
//! - `russh`/`russh-sftp` are already this crate's real client dependencies
//!   for production code, so the fixture exercises the *actual* wire
//!   protocol end to end (not a mock or stub) - it is an independent server
//!   implementation from the client code under test, so a round trip through
//!   it genuinely verifies wire compatibility, just as connecting to a real
//!   `sshd` would.
//!
//! Exposed unconditionally (not behind `#[cfg(test)]`) so this module is
//! usable as a `dev-dependency` fixture from other crates' tests too (task
//! 0104's `fm-vfs-sftp`, and future SSH-terminal consumers), matching the
//! task's requirement that the fixture be reusable rather than private to
//! one test file.
//!
//! ## Filesystem model
//!
//! The fixture serves real files under a real temporary directory
//! ([`SshFixture::root`]), translating client-presented paths the way a
//! real SFTP server does: the wire protocol is always Unix-style
//! (forward-slash-separated, rooted at `/`), so every incoming path is
//! resolved relative to `root` regardless of the host OS's native path
//! syntax (this matters on Windows, where `root`'s real path has a drive
//! letter and backslashes that can't appear in an SFTP wire path). Tests
//! address files with root-relative Unix-style segments (see
//! `SshFixture::path`'s callers), not `root`'s native path.

use std::collections::HashMap;
use std::io::SeekFrom;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use russh::keys::{Algorithm, PrivateKey, PublicKey};
use russh::server::{
    Auth, ChannelOpenHandle, Config as ServerConfig, Handler as ServerHandler, Msg,
    Server as ServerTrait, VerifiedPublicKey,
};
use russh::{Channel, ChannelId, Pty};
use russh_sftp::protocol::{
    Attrs, Data, File as SftpFile, FileAttributes, Handle as SftpHandle, Name, OpenFlags, Status,
    StatusCode,
};
use tokio::fs::File as TokioFile;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;

/// Username the fixture accepts.
pub const FIXTURE_USERNAME: &str = "fixture-user";
/// Password the fixture accepts when password authentication is enabled.
pub const FIXTURE_PASSWORD: &str = "fixture-password";

/// One-time code the fixture's keyboard-interactive login asks for after the password.
pub const FIXTURE_ONE_TIME_CODE: &str = "123456";

/// How the fixture answers `exec` requests (task 0506).
///
/// By default a command is only recorded and accepted, which is all the shell-channel tests need.
/// With [`SshFixture::run_commands`] it really runs the command with `sh -c` in the fixture's
/// real root: the SFTP root `/` is a temporary directory, so every quoted absolute path
/// (`'/a/b'`) in the command is rewritten to the real one first and the real root is stripped
/// from the output again, which makes remote paths look the way an SFTP client sees them.
#[derive(Default)]
pub struct ExecBehaviour {
    run: std::sync::atomic::AtomicBool,
    refuse: std::sync::atomic::AtomicBool,
    missing: std::sync::Mutex<Vec<String>>,
    no_copy_data: std::sync::atomic::AtomicBool,
    stall: std::sync::Mutex<Option<(u64, std::time::Duration)>>,
}

/// A running in-process SSH+SFTP fixture server.
pub struct SshFixture {
    /// The loopback address the fixture is listening on.
    pub addr: SocketAddr,
    /// The real temporary directory files are served from/into.
    pub root: tempfile::TempDir,
    /// The fixture's host key.
    pub host_key: PrivateKey,
    /// The fixture host key's SHA-256 fingerprint.
    pub host_key_fingerprint: String,
    /// A client private key the fixture accepts for public-key
    /// authentication.
    pub authorized_client_key: PrivateKey,
    /// The most recent `exec` request's command bytes, if any (task 0105's
    /// shell-channel tests use this to verify a `cd <dir>`-prefixed command
    /// was sent, and that it was quoted correctly).
    pub last_exec_command: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    /// How many channels clients have closed.
    pub closed_channels: Arc<std::sync::atomic::AtomicUsize>,
    /// How many `direct-tcpip` channels this fixture has opened as a jump host.
    pub forwarded_connections: Arc<std::sync::atomic::AtomicUsize>,
    exec: Arc<ExecBehaviour>,
    accept_task: JoinHandle<()>,
}

impl Drop for SshFixture {
    fn drop(&mut self) {
        self.accept_task.abort();
    }
}

impl SshFixture {
    /// Starts a fixture bound to an ephemeral localhost port, with a freshly
    /// generated host key and one authorized client key (for public-key
    /// authentication tests).
    pub async fn start() -> Self {
        Self::start_with_read_delay(std::time::Duration::ZERO).await
    }

    /// Like [`Self::start`], but with an artificial delay inserted before
    /// every SFTP `read` response.
    ///
    /// The fixture otherwise streams over loopback with no real disk I/O
    /// wait, so a client reading a large file can complete a transfer within
    /// a single scheduling turn - too fast for a test racing another task
    /// against "is this still in progress" (e.g. requesting cancellation
    /// mid-transfer) to reliably win under CI scheduling contention. A small
    /// per-read delay forces a real, timer-driven yield on every chunk,
    /// giving the rest of the runtime a guaranteed opportunity to run
    /// between chunks regardless of system load.
    pub async fn start_with_read_delay(read_delay: std::time::Duration) -> Self {
        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
            .expect("generating a fixture host key must succeed");
        let host_key_fingerprint = crate::fingerprint::fingerprint_of(host_key.public_key());
        let authorized_client_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
            .expect("generating a fixture client key must succeed");

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binding an ephemeral fixture port must succeed");
        let addr = listener
            .local_addr()
            .expect("a bound listener must have a local address");

        let server_config = Arc::new(ServerConfig {
            keys: vec![host_key.clone()],
            ..Default::default()
        });

        let root = tempfile::tempdir().expect("creating a fixture root directory must succeed");
        let authorized_public_key = authorized_client_key.public_key().clone();
        let last_exec_command = Arc::new(std::sync::Mutex::new(None));
        let forwarded_connections = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let closed_channels = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let exec = Arc::new(ExecBehaviour::default());
        let mut server = FixtureServer {
            exec: exec.clone(),
            root: root.path().to_path_buf(),
            authorized_public_key,
            last_exec_command: last_exec_command.clone(),
            read_delay,
            forwarded_connections: forwarded_connections.clone(),
            closed_channels: closed_channels.clone(),
        };

        let accept_task = tokio::spawn(async move {
            let _ = server.run_on_socket(server_config, &listener).await;
        });

        Self {
            addr,
            root,
            host_key,
            host_key_fingerprint,
            authorized_client_key,
            last_exec_command,
            closed_channels,
            forwarded_connections,
            exec,
            accept_task,
        }
    }

    /// Makes the fixture really run `exec` commands (see [`ExecBehaviour`]); needs a POSIX `sh`.
    pub fn run_commands(&self) {
        self.exec
            .run
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Stops the fixture advertising the SFTP `copy-data` extension, like an older OpenSSH.
    pub fn withhold_copy_data(&self) {
        self.exec
            .no_copy_data
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Holds back the reply to the first SFTP read at or past `offset`, once. A wait longer than
    /// the client's request timeout makes it give up on the link and reconnect.
    pub fn stall_read_once(&self, offset: u64, wait: std::time::Duration) {
        *self.exec.stall.lock().expect("fixture stall lock poisoned") = Some((offset, wait));
    }

    /// Makes the fixture refuse every `exec` request, like a server that disallows commands.
    pub fn refuse_commands(&self) {
        self.exec
            .refuse
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Makes a command whose program is `program` answer "not found" with status 127, like a server
    /// without that tool installed.
    pub fn lack_command(&self, program: &str) {
        self.exec
            .missing
            .lock()
            .expect("fixture exec lock poisoned")
            .push(program.to_owned());
    }

    /// A path under the fixture's real root directory.
    #[must_use]
    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.path().join(relative)
    }

    /// The virtual SFTP root path (`/`), for building remote-path text -
    /// see the module doc's "Filesystem model" section for why this is
    /// `/` rather than `root`'s real, host-native path.
    #[must_use]
    pub fn root_path_string(&self) -> String {
        "/".to_owned()
    }
}

#[derive(Clone)]
struct FixtureServer {
    exec: Arc<ExecBehaviour>,
    root: PathBuf,
    authorized_public_key: PublicKey,
    last_exec_command: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    read_delay: std::time::Duration,
    forwarded_connections: Arc<std::sync::atomic::AtomicUsize>,
    closed_channels: Arc<std::sync::atomic::AtomicUsize>,
}

impl ServerTrait for FixtureServer {
    type Handler = FixtureSshHandler;

    fn new_client(&mut self, _peer_addr: Option<SocketAddr>) -> Self::Handler {
        FixtureSshHandler {
            exec: self.exec.clone(),
            root: self.root.clone(),
            authorized_public_key: self.authorized_public_key.clone(),
            channels: Arc::new(AsyncMutex::new(HashMap::new())),
            last_exec_command: self.last_exec_command.clone(),
            read_delay: self.read_delay,
            keyboard_round: 0,
            unechoed_channels: std::collections::HashSet::new(),
            forwarded_connections: self.forwarded_connections.clone(),
            closed_channels: self.closed_channels.clone(),
        }
    }
}

struct FixtureSshHandler {
    exec: Arc<ExecBehaviour>,
    root: PathBuf,
    authorized_public_key: PublicKey,
    channels: Arc<AsyncMutex<HashMap<ChannelId, Channel<Msg>>>>,
    last_exec_command: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    read_delay: std::time::Duration,
    keyboard_round: u8,
    /// Tunnel and SFTP channels: their data is protocol, so it is never echoed back.
    unechoed_channels: std::collections::HashSet<ChannelId>,
    forwarded_connections: Arc<std::sync::atomic::AtomicUsize>,
    closed_channels: Arc<std::sync::atomic::AtomicUsize>,
}

impl ServerHandler for FixtureSshHandler {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        if user == FIXTURE_USERNAME && password == FIXTURE_PASSWORD {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    /// Two rounds, like a password followed by a one-time code: the password (no echo), then
    /// the code (echo). Either wrong answer rejects.
    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<russh::server::Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        if user != FIXTURE_USERNAME {
            return Ok(Auth::reject());
        }
        let answers: Option<Vec<String>> = response.map(|response| {
            response
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .collect()
        });
        match (self.keyboard_round, answers) {
            (0, None) => {
                self.keyboard_round = 1;
                Ok(Auth::Partial {
                    name: "Login".into(),
                    instructions: "Enter your password".into(),
                    prompts: vec![("Password: ".into(), false)].into(),
                })
            }
            (1, Some(answers)) if answers == [FIXTURE_PASSWORD] => {
                self.keyboard_round = 2;
                Ok(Auth::Partial {
                    name: "Second factor".into(),
                    instructions: "".into(),
                    prompts: vec![("Verification code: ".into(), true)].into(),
                })
            }
            (2, Some(answers)) if answers == [FIXTURE_ONE_TIME_CODE] => Ok(Auth::Accept),
            _ => {
                self.keyboard_round = 0;
                Ok(Auth::reject())
            }
        }
    }

    /// Accepts a certificate for the authorized client key (no CA check: the fixture only
    /// proves the client sends one).
    async fn auth_openssh_certificate(
        &mut self,
        user: &str,
        certificate: &russh::keys::Certificate,
    ) -> Result<Auth, Self::Error> {
        if user == FIXTURE_USERNAME
            && certificate.public_key() == self.authorized_public_key.key_data()
        {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    /// Acts as a jump host: connects to loopback targets and pipes the channel to them.
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        let Ok(port) = u16::try_from(port_to_connect) else {
            return Ok(());
        };
        let is_loopback = host_to_connect == "localhost"
            || host_to_connect
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        if !is_loopback {
            return Ok(());
        }
        let Ok(mut target) = tokio::net::TcpStream::connect((host_to_connect, port)).await else {
            return Ok(());
        };
        self.unechoed_channels.insert(channel.id());
        reply.accept().await;
        tokio::spawn(async move {
            let (mut channel_read, mut channel_write) = tokio::io::split(channel.into_stream());
            let (mut target_read, mut target_write) = target.split();
            let _ = tokio::join!(
                tokio::io::copy(&mut channel_read, &mut target_write),
                tokio::io::copy(&mut target_read, &mut channel_write),
            );
        });
        self.forwarded_connections
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        if user == FIXTURE_USERNAME && *key.public_key == self.authorized_public_key {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        self.channels.lock().await.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel_id: ChannelId,
        name: &str,
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" {
            session.channel_failure(channel_id)?;
            return Ok(());
        }
        let Some(channel) = self.channels.lock().await.remove(&channel_id) else {
            session.channel_failure(channel_id)?;
            return Ok(());
        };
        // Its input is protocol, not shell typing: an echo would land among the SFTP replies.
        self.unechoed_channels.insert(channel_id);
        session.channel_success(channel_id)?;
        russh_sftp::server::run(
            channel.into_stream(),
            FixtureSftpHandler::new(self.root.clone(), self.read_delay, self.exec.clone()),
        )
        .await;
        Ok(())
    }

    /// Accepts any PTY request unconditionally (task 0105's shell-channel
    /// tests only care that the request round-trips, not real terminal
    /// semantics).
    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(Pty, u32)],
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    /// Accepts a shell request; the fixture never actually spawns a real
    /// login shell process (see [`Self::data`]'s echo behavior below).
    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    /// Records the `exec` command text (for `cd <dir> && exec $SHELL`
    /// quoting assertions) and accepts the request.
    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        *self
            .last_exec_command
            .lock()
            .expect("fixture exec-command lock poisoned") = Some(data.to_vec());
        if self.exec.refuse.load(std::sync::atomic::Ordering::SeqCst) {
            session.channel_failure(channel)?;
            return Ok(());
        }
        session.channel_success(channel)?;
        if self.exec.run.load(std::sync::atomic::Ordering::SeqCst) {
            let command = String::from_utf8_lossy(data).into_owned();
            let missing = self
                .exec
                .missing
                .lock()
                .expect("fixture exec lock poisoned")
                .clone();
            let root = self.root.clone();
            let handle = session.handle();
            tokio::spawn(async move {
                let (stdout, stderr, status) = run_fixture_command(&root, &command, &missing).await;
                let _ = handle.data(channel, stdout).await;
                if !stderr.is_empty() {
                    let _ = handle.extended_data(channel, 1, stderr).await;
                }
                let _ = handle.exit_status_request(channel, status).await;
                let _ = handle.eof(channel).await;
                let _ = handle.close(channel).await;
            });
        }
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)?;
        Ok(())
    }

    /// Counts closed channels (task 0515: an ended terminal closes its own).
    async fn channel_close(
        &mut self,
        _channel: ChannelId,
        _session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        self.closed_channels
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    /// Echoes every byte back on the same channel, standing in for a real
    /// remote shell so tests can verify the client's read/write plumbing
    /// against a genuine `russh` server without needing an actual login
    /// shell subprocess.
    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        if !self.unechoed_channels.contains(&channel) {
            session.data(channel, data.to_vec())?;
        }
        Ok(())
    }
}

enum FixtureHandle {
    File(TokioFile),
    Dir {
        entries: Vec<(String, std::fs::Metadata)>,
        sent: bool,
    },
}

/// Opens a file or directory so that its times can be set.
fn open_for_times(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(not(windows))]
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0000_0100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        options
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    options.open(path)
}

struct FixtureSftpHandler {
    root: PathBuf,
    handles: HashMap<String, FixtureHandle>,
    next_handle_id: u64,
    read_delay: std::time::Duration,
    exec: Arc<ExecBehaviour>,
}

impl FixtureSftpHandler {
    fn new(root: PathBuf, read_delay: std::time::Duration, exec: Arc<ExecBehaviour>) -> Self {
        Self {
            exec,
            root,
            handles: HashMap::new(),
            next_handle_id: 0,
            read_delay,
        }
    }

    fn allocate_handle(&mut self, handle: FixtureHandle) -> String {
        self.next_handle_id += 1;
        let id = self.next_handle_id.to_string();
        self.handles.insert(id.clone(), handle);
        id
    }

    /// Resolves an SFTP wire path (always Unix-style, rooted at `/`) to a
    /// real path under [`Self::root`] - see the module doc's "Filesystem
    /// model" section.
    fn resolve(&self, path: &str) -> PathBuf {
        match path.trim_start_matches('/') {
            "" => self.root.clone(),
            relative => self.root.join(relative),
        }
    }
}

fn ok_status(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".to_owned(),
        language_tag: "en-US".to_owned(),
    }
}

fn map_io_error(error: &std::io::Error) -> StatusCode {
    match error.kind() {
        std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
}

impl russh_sftp::server::Handler for FixtureSftpHandler {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<russh_sftp::protocol::Version, Self::Error> {
        let mut version = russh_sftp::protocol::Version::new();
        if !self
            .exec
            .no_copy_data
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            version
                .extensions
                .insert("copy-data".to_owned(), "1".to_owned());
        }
        Ok(version)
    }

    /// `copy-data` (OpenSSH 9.0): copies a byte range between two open handles on the server.
    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<russh_sftp::protocol::Packet, Self::Error> {
        if request != "copy-data" {
            return Err(StatusCode::OpUnsupported);
        }
        let (from, offset, length, to, to_offset) =
            parse_copy_data(&data).ok_or(StatusCode::BadMessage)?;
        let Some(FixtureHandle::File(mut source)) = self.handles.remove(&from) else {
            return Err(StatusCode::Failure);
        };
        let mut bytes = Vec::new();
        let read = async {
            source.seek(SeekFrom::Start(offset)).await?;
            if length == 0 {
                source.read_to_end(&mut bytes).await?;
            } else {
                (&mut source).take(length).read_to_end(&mut bytes).await?;
            }
            Ok::<(), std::io::Error>(())
        }
        .await;
        self.handles.insert(from, FixtureHandle::File(source));
        read.map_err(|error| map_io_error(&error))?;
        let Some(FixtureHandle::File(target)) = self.handles.get_mut(&to) else {
            return Err(StatusCode::Failure);
        };
        target
            .seek(SeekFrom::Start(to_offset))
            .await
            .map_err(|error| map_io_error(&error))?;
        target
            .write_all(&bytes)
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(russh_sftp::protocol::Packet::Status(ok_status(id)))
    }

    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<SftpHandle, Self::Error> {
        let mut options = tokio::fs::OpenOptions::new();
        options.read(pflags.contains(OpenFlags::READ));
        options.write(pflags.contains(OpenFlags::WRITE) || pflags.contains(OpenFlags::APPEND));
        options.append(pflags.contains(OpenFlags::APPEND));
        if pflags.contains(OpenFlags::CREATE) {
            if pflags.contains(OpenFlags::EXCLUDE) {
                options.create_new(true);
            } else {
                options.create(true);
            }
        }
        options.truncate(pflags.contains(OpenFlags::TRUNCATE));

        let file = options
            .open(self.resolve(&filename))
            .await
            .map_err(|error| map_io_error(&error))?;
        let handle = self.allocate_handle(FixtureHandle::File(file));
        Ok(SftpHandle { id, handle })
    }

    async fn close(&mut self, id: u32, handle: String) -> Result<Status, Self::Error> {
        self.handles.remove(&handle);
        Ok(ok_status(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        if !self.read_delay.is_zero() {
            tokio::time::sleep(self.read_delay).await;
        }
        let stall = self
            .exec
            .stall
            .lock()
            .expect("fixture stall lock poisoned")
            .take_if(|(from, _)| offset >= *from);
        if let Some((_, wait)) = stall {
            tokio::time::sleep(wait).await;
        }
        let Some(FixtureHandle::File(file)) = self.handles.get_mut(&handle) else {
            return Err(StatusCode::Failure);
        };
        file.seek(SeekFrom::Start(offset))
            .await
            .map_err(|error| map_io_error(&error))?;
        let mut buffer = vec![0_u8; len as usize];
        let read = file
            .read(&mut buffer)
            .await
            .map_err(|error| map_io_error(&error))?;
        if read == 0 {
            return Err(StatusCode::Eof);
        }
        buffer.truncate(read);
        Ok(Data { id, data: buffer })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        let Some(FixtureHandle::File(file)) = self.handles.get_mut(&handle) else {
            return Err(StatusCode::Failure);
        };
        file.seek(SeekFrom::Start(offset))
            .await
            .map_err(|error| map_io_error(&error))?;
        file.write_all(&data)
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(ok_status(id))
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let metadata = tokio::fs::symlink_metadata(self.resolve(&path))
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let metadata = tokio::fs::metadata(self.resolve(&path))
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn fstat(&mut self, id: u32, handle: String) -> Result<Attrs, Self::Error> {
        let Some(FixtureHandle::File(file)) = self.handles.get(&handle) else {
            return Err(StatusCode::Failure);
        };
        let metadata = file
            .metadata()
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<SftpHandle, Self::Error> {
        let mut reader = tokio::fs::read_dir(self.resolve(&path))
            .await
            .map_err(|error| map_io_error(&error))?;
        let mut entries = Vec::new();
        while let Some(entry) = reader
            .next_entry()
            .await
            .map_err(|error| map_io_error(&error))?
        {
            let metadata = entry
                .metadata()
                .await
                .map_err(|error| map_io_error(&error))?;
            entries.push((entry.file_name().to_string_lossy().into_owned(), metadata));
        }
        let handle = self.allocate_handle(FixtureHandle::Dir {
            entries,
            sent: false,
        });
        Ok(SftpHandle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: String) -> Result<Name, Self::Error> {
        let Some(FixtureHandle::Dir { entries, sent }) = self.handles.get_mut(&handle) else {
            return Err(StatusCode::Failure);
        };
        if *sent {
            return Err(StatusCode::Eof);
        }
        *sent = true;
        let files = entries
            .iter()
            .map(|(name, metadata)| SftpFile::new(name.clone(), FileAttributes::from(metadata)))
            .collect();
        Ok(Name { id, files })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: String,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        // Mirrors an OpenSSH server: SFTPv3 `SETSTAT` carries the permission bits and numeric
        // owner/group, which the fixture applies to the real file under its temporary root.
        let target = self.resolve(&path);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if attrs.uid.is_some() || attrs.gid.is_some() {
                let (uid, gid) = (attrs.uid, attrs.gid);
                let owned = target.clone();
                tokio::task::spawn_blocking(move || std::os::unix::fs::lchown(owned, uid, gid))
                    .await
                    .map_err(|_| StatusCode::Failure)?
                    .map_err(|error| map_io_error(&error))?;
            }
            if let Some(mode) = attrs.permissions {
                tokio::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode & 0o7777))
                    .await
                    .map_err(|error| map_io_error(&error))?;
            }
        }
        if let Some(mtime) = attrs.mtime {
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(u64::from(mtime));
            let owned = target.clone();
            tokio::task::spawn_blocking(move || {
                open_for_times(&owned).and_then(|file| file.set_modified(at))
            })
            .await
            .map_err(|_| StatusCode::Failure)?
            .map_err(|error| map_io_error(&error))?;
        }
        // Windows has no permission bits or numeric owner to apply; OpenSSH there accepts the
        // request all the same.
        Ok(ok_status(id))
    }

    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
        tokio::fs::remove_file(self.resolve(&filename))
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(ok_status(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: String,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        tokio::fs::create_dir(self.resolve(&path))
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(ok_status(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        tokio::fs::remove_dir(self.resolve(&path))
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(ok_status(id))
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: String,
        newpath: String,
    ) -> Result<Status, Self::Error> {
        tokio::fs::rename(self.resolve(&oldpath), self.resolve(&newpath))
            .await
            .map_err(|error| map_io_error(&error))?;
        Ok(ok_status(id))
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
        let resolved = self.resolve(&path);
        let canonical = match tokio::fs::canonicalize(&resolved).await {
            Ok(canonical) => {
                let relative = canonical.strip_prefix(&self.root).unwrap_or(&canonical);
                let mut virtual_path = String::from("/");
                virtual_path.push_str(&relative.to_string_lossy().replace('\\', "/"));
                virtual_path
            }
            Err(_) => path,
        };
        Ok(Name {
            id,
            files: vec![SftpFile::dummy(canonical)],
        })
    }
}

/// Runs one fixture `exec` command with `sh -c` in `root` (see [`ExecBehaviour`]).
async fn run_fixture_command(
    root: &std::path::Path,
    command: &str,
    missing: &[String],
) -> (Vec<u8>, Vec<u8>, u32) {
    let program = command.split_whitespace().next().unwrap_or("");
    if missing.iter().any(|name| name == program) {
        return (
            Vec::new(),
            format!("sh: {program}: command not found\n").into_bytes(),
            127,
        );
    }
    let real_root = root.to_string_lossy().into_owned();
    // Every path the client quotes starts with `'/`; point it at the real root.
    // (A placeholder keeps the second replacement away from the text the first one wrote.)
    let rewritten = command
        .replace("'/'", "'\u{1}'")
        .replace("'/", &format!("'{real_root}/"))
        .replace("'\u{1}'", &format!("'{real_root}'"));
    let output = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(&rewritten)
        .current_dir(root)
        .output()
        .await;
    match output {
        Ok(output) => {
            let strip = |bytes: Vec<u8>| {
                String::from_utf8_lossy(&bytes)
                    .replace(&format!("{real_root}/"), "/")
                    .replace(&real_root, "/")
                    .into_bytes()
            };
            (
                strip(output.stdout),
                strip(output.stderr),
                output.status.code().map_or(1, |code| code as u32),
            )
        }
        Err(error) => (Vec::new(), error.to_string().into_bytes(), 126),
    }
}

/// The fields of a `copy-data` request: source handle, offset, length (0 = to the end), target
/// handle and offset.
fn parse_copy_data(data: &[u8]) -> Option<(String, u64, u64, String, u64)> {
    fn take<'a>(data: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
        let (head, rest) = data.split_at_checked(length)?;
        *data = rest;
        Some(head)
    }
    fn string(data: &mut &[u8]) -> Option<String> {
        let length = u32::from_be_bytes(take(data, 4)?.try_into().ok()?) as usize;
        String::from_utf8(take(data, length)?.to_vec()).ok()
    }
    fn number(data: &mut &[u8]) -> Option<u64> {
        Some(u64::from_be_bytes(take(data, 8)?.try_into().ok()?))
    }
    let mut data = data;
    let from = string(&mut data)?;
    let offset = number(&mut data)?;
    let length = number(&mut data)?;
    let to = string(&mut data)?;
    let to_offset = number(&mut data)?;
    Some((from, offset, length, to, to_offset))
}
