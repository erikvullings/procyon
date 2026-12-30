//! Persistent, location-keyed PTY sessions for the embedded terminal drawer
//! (task 0126), extended to locations backed by an SSH connection (task
//! 0105): a `file:` location spawns a local shell via `portable-pty`, while
//! a `sftp:` location drives a real remote PTY over `fm-application`'s
//! [`FileManagerService::open_remote_shell`] instead.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::session::{Backend, LocalBackend, RemoteBackend, Session, lock};
use crate::shell_integration;
use fm_application::{FileManagerService, RemoteShellChannel, RemoteShellEvent};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use serde::Serialize;
use uuid::Uuid;

/// Where a session's events go. Returns `false` once the listener is gone, which drops it.
/// It is called while the session's output is locked, so it must neither block nor call back
/// into the registry.
pub type TerminalSink = Box<dyn Fn(TerminalEvent) -> bool + Send>;

/// What a host with remote clients bounds. Without limits (the desktop app) shells live until
/// they exit or are closed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalLimits {
    /// The most shells alive at once.
    pub max_sessions: usize,
    /// A shell with no view and no input or output for this long is ended.
    pub idle_timeout: Duration,
}

/// The longest time between two looks for idle shells.
const REAP_INTERVAL: Duration = Duration::from_secs(60);

/// What to open.
#[derive(Clone, Copy, Debug)]
pub struct OpenTerminal<'a> {
    /// The folder, as a `file:` or `sftp:` URI.
    pub location_uri: &'a str,
    /// The folder's native path; required for a `file:` URI.
    pub native_path: Option<&'a Path>,
    /// The view's grid.
    pub size: TerminalSize,
    /// Whether a new shell gets the command-block hooks.
    pub shell_integration: bool,
    /// Who the view belongs to, for [`TerminalRegistry::close_owned_by`].
    pub owner: Option<Uuid>,
}

/// One view of one shell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalAttachment {
    /// The shell's id, unique for every started shell.
    pub session: String,
    /// The view, for [`TerminalRegistry::detach`].
    pub view: u64,
}

/// A terminal grid in character cells.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalSize {
    /// Width in cells.
    pub columns: u16,
    /// Height in cells.
    pub rows: u16,
}

impl TerminalSize {
    pub(crate) fn pty(self) -> PtySize {
        PtySize {
            rows: self.rows,
            cols: self.columns,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

/// How long a remote shell must be silent after its first output before the hook line is typed.
const REMOTE_HOOK_QUIET: std::time::Duration = std::time::Duration::from_millis(400);

/// The shell a local terminal starts, by name, for the assistant's context (task 0333): the
/// basename of `$SHELL` (`ComSpec` on Windows), or `unknown`.
pub fn default_shell_name() -> String {
    let program = if cfg!(windows) {
        std::env::var("ComSpec").ok()
    } else {
        std::env::var("SHELL").ok()
    };
    shell_name_from(program.as_deref())
}

/// The basename of a shell program path; `unknown` for none or an empty one.
pub fn shell_name_from(program: Option<&str>) -> String {
    program
        .and_then(|path| Path::new(path).file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// The user's default shell as a login shell (`-zsh` argv0 on Unix, `%ComSpec%` on Windows), so
/// it sees the same `PATH` as a regular terminal rather than the minimal environment a GUI app
/// inherits.
fn local_shell_command(cwd: &Path) -> CommandBuilder {
    with_terminal_env(CommandBuilder::new_default_prog(), cwd)
}

/// On Windows, `cmd.exe` (the default shell) started so it reports its folder at each prompt.
fn windows_cmd_command(cwd: &Path) -> Option<CommandBuilder> {
    if !cfg!(windows) {
        return None;
    }
    let comspec = std::env::var_os("COMSPEC").map(PathBuf::from);
    let prompt = std::env::var("PROMPT").ok();
    shell_integration::cmd_command(comspec.as_deref(), cwd, prompt.as_deref())
        .map(|command| with_terminal_env(command, cwd))
}

/// The same terminal environment for any shell command this module starts.
fn with_terminal_env(mut command: CommandBuilder, cwd: &Path) -> CommandBuilder {
    command.cwd(cwd);
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    // In the browser host the shell is driven from another machine.
    for variable in fm_application::SECRET_ENVIRONMENT_VARIABLES {
        command.env_remove(variable);
    }
    command
}

/// What a session tells its listeners.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "type", content = "data")]
pub enum TerminalEvent {
    /// Bytes the shell printed.
    Output(Vec<u8>),
    /// The shell ended.
    Exited,
}

/// Why a terminal call failed.
#[derive(Debug, thiserror::Error)]
pub enum TerminalError {
    /// Neither a local folder nor an SSH location.
    #[error("embedded terminals are not available for this location")]
    UnsupportedLocation,
    /// No live session has this id.
    #[error("terminal session `{0}` does not exist")]
    UnknownSession(String),
    /// [`TerminalLimits::max_sessions`] shells are already running.
    #[error("too many shells are open; close one first")]
    TooManyShells,
    /// The shell has not read the input already waiting for it.
    #[error("the shell is not reading its input")]
    InputOverflow,
    /// The PTY or SSH channel failed.
    #[error("terminal backend failed: {0}")]
    Backend(String),
}

impl Serialize for TerminalError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

/// One embedded-terminal location: either a local filesystem directory, or a
/// directory reachable over an already-configured SSH connection (task
/// 0105).
enum TerminalLocation {
    Local(PathBuf),
    Remote {
        connection_id: Uuid,
        remote_path: String,
    },
}

impl TerminalLocation {
    fn parse(uri: &str) -> Result<Self, TerminalError> {
        if let Some(path) = uri.strip_prefix("file://") {
            return Ok(Self::Local(PathBuf::from(path)));
        }
        if let Some(remainder) = uri.strip_prefix("sftp://") {
            let (connection_id, path) = remainder
                .split_once('/')
                .ok_or(TerminalError::UnsupportedLocation)?;
            let connection_id =
                Uuid::parse_str(connection_id).map_err(|_| TerminalError::UnsupportedLocation)?;
            let remote_path = decode_percent_path(path)?;
            return Ok(Self::Remote {
                connection_id,
                remote_path,
            });
        }
        Err(TerminalError::UnsupportedLocation)
    }

    /// The host-agnostic key one persistent terminal session is stored
    /// under - `local:`/`ssh:`-prefixed so the two schemes' keys can never
    /// collide.
    fn key(&self) -> String {
        match self {
            Self::Local(path) => format!("local:{}", path.display()),
            Self::Remote {
                connection_id,
                remote_path,
            } => format!("ssh:{connection_id}:{remote_path}"),
        }
    }
}

/// Percent-decodes a `sftp://<connection-id>/<path>` URI's path segments
/// back into real text (e.g. `%20` -> a space), mirroring `fm-vfs-sftp`'s own
/// `ParsedSftpLocation` (private to that crate, so not reusable directly
/// here) - each consumer of this scheme decodes it straight off the URI text
/// rather than reaching into another crate's internals, matching that
/// module's own documented convention.
fn decode_percent_path(path: &str) -> Result<String, TerminalError> {
    if path.is_empty() {
        return Ok("/".to_owned());
    }
    let mut segments = Vec::new();
    for segment in path.split('/') {
        let bytes = segment.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%'
                && index + 2 < bytes.len()
                && let (Some(high), Some(low)) =
                    (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                decoded.push(high * 16 + low);
                index += 3;
                continue;
            }
            decoded.push(bytes[index]);
            index += 1;
        }
        segments.push(String::from_utf8(decoded).map_err(|_| TerminalError::UnsupportedLocation)?);
    }
    Ok(format!("/{}", segments.join("/")))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[derive(Default)]
struct Table {
    sessions: HashMap<String, Arc<Session>>,
    /// Location key to the id of its one live session.
    keys: HashMap<String, String>,
}

#[derive(Default)]
struct Shared {
    table: Mutex<Table>,
}

impl Shared {
    fn session(&self, id: &str) -> Option<Arc<Session>> {
        lock(&self.table).sessions.get(id).cloned()
    }

    fn of_key(&self, key: &str) -> Option<(String, Arc<Session>)> {
        let table = lock(&self.table);
        let id = table.keys.get(key)?;
        Some((id.clone(), Arc::clone(table.sessions.get(id)?)))
    }

    /// Forgets the session and ends its shell; every view is told it exited.
    fn end(&self, id: &str) -> bool {
        let session = {
            let mut table = lock(&self.table);
            let Some(session) = table.sessions.remove(id) else {
                return false;
            };
            if table.keys.get(session.key()).is_some_and(|kept| kept == id) {
                table.keys.remove(session.key());
            }
            session
        };
        session.end();
        true
    }

    fn end_matching(&self, matches: impl Fn(&Session) -> bool) -> usize {
        let ids: Vec<String> = lock(&self.table)
            .sessions
            .iter()
            .filter(|(_, session)| matches(session))
            .map(|(id, _)| id.clone())
            .collect();
        ids.iter().filter(|id| self.end(id)).count()
    }
}

/// Owns one live terminal session per backing location, independent of UI
/// panes.
///
/// A session that ends (its process or SSH channel closes, or it is closed) is removed, so the
/// next open of its location starts a fresh shell (task 0105's "surfaces a clear disconnected
/// state" acceptance criterion needs a real redial path, not just a UI message). Every shell has
/// its own id, so a view of an ended shell cannot type into its successor.
#[derive(Default)]
pub struct TerminalRegistry {
    shared: Arc<Shared>,
    /// Serialises the opens of one location, so that it gets one shell.
    opening: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    limits: Option<TerminalLimits>,
    /// Folder for the shell-integration wrapper files (task 0333). `None` disables integration.
    wrapper_dir: Option<PathBuf>,
}

impl TerminalRegistry {
    /// A registry whose new local shells may be started with command-block integration, using
    /// wrapper files kept in `wrapper_dir`.
    pub fn with_wrapper_dir(wrapper_dir: PathBuf) -> Self {
        Self {
            wrapper_dir: Some(wrapper_dir),
            ..Self::default()
        }
    }

    /// Bounds the number of shells and ends unattended ones.
    #[must_use]
    pub fn with_limits(mut self, limits: TerminalLimits) -> Self {
        self.limits = Some(limits);
        let shared: Weak<Shared> = Arc::downgrade(&self.shared);
        // Ends with the registry: the weak reference stops upgrading.
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(REAP_INTERVAL.min(limits.idle_timeout));
                let Some(shared) = shared.upgrade() else {
                    break;
                };
                shared.end_matching(|session| session.is_idle(limits.idle_timeout));
            }
        });
        self
    }

    /// Ends the shells that no view shows and that have been quiet for the idle timeout. Returns
    /// how many.
    pub fn reap_idle(&self) -> usize {
        self.limits.map_or(0, |limits| {
            self.shared
                .end_matching(|session| session.is_idle(limits.idle_timeout))
        })
    }

    /// Ends one session and its shell. Returns whether a session with that id existed.
    pub fn close(&self, id: &str) -> bool {
        self.shared.end(id)
    }

    /// Ends every shell that `owner` opened or attached to. Returns how many.
    pub fn close_owned_by(&self, owner: Uuid) -> usize {
        self.shared
            .end_matching(|session| session.is_owned_by(owner))
    }

    /// Stops sending a shell's events to one view. The shell keeps running.
    pub fn detach(&self, attachment: &TerminalAttachment) {
        if let Some(session) = self.shared.session(&attachment.session) {
            session.detach(attachment.view);
        }
    }

    /// Opens (or reuses) the terminal session for a location, dispatching
    /// to a local PTY (`native_path` must be `Some`) or a remote SSH shell
    /// channel (opened through `service`, task 0105) depending on the
    /// location's scheme.
    pub async fn open(
        &self,
        service: &FileManagerService,
        request: OpenTerminal<'_>,
        sink: TerminalSink,
    ) -> Result<TerminalAttachment, TerminalError> {
        let location = TerminalLocation::parse(request.location_uri)?;
        let key = location.key();
        let gate = self.gate(&key);
        let _opening = gate.lock().await;

        let mut sink = sink;
        if let Some((id, session)) = self.shared.of_key(&key) {
            match session.attach(sink, request.owner) {
                Ok(view) => {
                    if let Err(error) = session.resize(&id, request.size).await {
                        session.detach(view);
                        return Err(error);
                    }
                    return Ok(TerminalAttachment { session: id, view });
                }
                // It ended just now; start the next one.
                Err(returned) => sink = returned,
            }
        }
        self.check_room()?;

        match location {
            TerminalLocation::Local(_) => {
                let cwd = request
                    .native_path
                    .ok_or(TerminalError::UnsupportedLocation)?;
                let command = if request.shell_integration {
                    self.integrated_shell_command(cwd)
                        .or_else(|| windows_cmd_command(cwd))
                        .unwrap_or_else(|| local_shell_command(cwd))
                } else {
                    local_shell_command(cwd)
                };
                self.start_local(key, command, request.size, request.owner, sink)
            }
            TerminalLocation::Remote {
                connection_id,
                remote_path,
            } => {
                let remote_channel = service
                    .open_remote_shell(
                        connection_id,
                        Some(&remote_path),
                        "xterm-256color",
                        request.size.columns,
                        request.size.rows,
                    )
                    .await
                    .map_err(|error| TerminalError::Backend(error.to_string()))?;
                self.start_remote(
                    key,
                    remote_channel,
                    request.shell_integration,
                    request.owner,
                    sink,
                )
            }
        }
    }

    /// The lock that opens of `key` hold.
    fn gate(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut opening = lock(&self.opening);
        opening.retain(|_, gate| Arc::strong_count(gate) > 1);
        Arc::clone(opening.entry(key.to_owned()).or_default())
    }

    fn check_room(&self) -> Result<(), TerminalError> {
        let Some(limits) = self.limits else {
            return Ok(());
        };
        self.reap_idle();
        if lock(&self.shared.table).sessions.len() >= limits.max_sessions {
            return Err(TerminalError::TooManyShells);
        }
        Ok(())
    }

    /// Lists a new session with its first view. This happens before its reader starts, so a shell
    /// that exits at once is not listed after it ended.
    fn insert(
        &self,
        session: Session,
        owner: Option<Uuid>,
        sink: TerminalSink,
    ) -> Result<(TerminalAttachment, Weak<Session>), TerminalError> {
        let Ok(view) = session.attach(sink, owner) else {
            unreachable!("a new session has not ended");
        };
        let session = Arc::new(session);
        let id = Uuid::new_v4().to_string();
        let mut table = lock(&self.shared.table);
        // Opens of other locations may have taken the last places meanwhile.
        if self
            .limits
            .is_some_and(|limits| table.sessions.len() >= limits.max_sessions)
        {
            drop(table);
            session.end();
            return Err(TerminalError::TooManyShells);
        }
        table.keys.insert(session.key().to_owned(), id.clone());
        table.sessions.insert(id.clone(), Arc::clone(&session));
        Ok((
            TerminalAttachment { session: id, view },
            Arc::downgrade(&session),
        ))
    }

    fn start_local(
        &self,
        key: String,
        command: CommandBuilder,
        size: TerminalSize,
        owner: Option<Uuid>,
        sink: TerminalSink,
    ) -> Result<TerminalAttachment, TerminalError> {
        let pair = native_pty_system().openpty(size.pty()).map_err(backend)?;
        let mut reader = pair.master.try_clone_reader().map_err(backend)?;
        let writer = pair.master.take_writer().map_err(backend)?;
        let child = pair.slave.spawn_command(command).map_err(backend)?;
        drop(pair.slave);
        let session = Session::new(
            key,
            Backend::Local(LocalBackend::new(child, pair.master, writer)),
        );
        let (attachment, session) = self.insert(session, owner, sink)?;
        let shared = Arc::downgrade(&self.shared);
        let id = attachment.session.clone();
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    // A closed session's output is read and dropped, or its shell could not exit.
                    Ok(read) => {
                        if let Some(session) = session.upgrade() {
                            session.record_and_broadcast(&buffer[..read]);
                        }
                    }
                }
            }
            if let Some(shared) = shared.upgrade() {
                shared.end(&id);
            }
        });
        Ok(attachment)
    }

    fn start_remote(
        &self,
        key: String,
        remote_channel: RemoteShellChannel,
        shell_integration: bool,
        owner: Option<Uuid>,
        sink: TerminalSink,
    ) -> Result<TerminalAttachment, TerminalError> {
        let RemoteShellChannel { mut reader, writer } = remote_channel;
        let hook_writer = writer.clone();
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let session = Session::new(
            key,
            Backend::Remote(RemoteBackend {
                writer,
                runtime: tokio::runtime::Handle::current(),
                _stop: stop,
            }),
        );
        let (attachment, session) = self.insert(session, owner, sink)?;
        let shared = Arc::downgrade(&self.shared);
        let id = attachment.session.clone();
        let pump = async move {
            // With integration on, the hook line goes in once the shell has been quiet for a
            // moment after its first output (its prompt), so MOTD text is not hidden.
            let mut pending_hook = shell_integration;
            let mut seen_output = false;
            loop {
                let event = if pending_hook && seen_output {
                    match tokio::time::timeout(REMOTE_HOOK_QUIET, reader.next()).await {
                        Ok(event) => event,
                        Err(_) => {
                            pending_hook = false;
                            let Some(session) = session.upgrade() else {
                                break;
                            };
                            session.record_and_broadcast(shell_integration::HIDE_ECHO);
                            let _ = hook_writer
                                .write(shell_integration::REMOTE_HOOK_LINE.as_bytes())
                                .await;
                            continue;
                        }
                    }
                } else {
                    reader.next().await
                };
                let Some(RemoteShellEvent::Data(bytes)) = event else {
                    break;
                };
                seen_output = true;
                let Some(session) = session.upgrade() else {
                    break;
                };
                session.record_and_broadcast(&bytes);
            }
        };
        tokio::spawn(async move {
            tokio::select! {
                () = pump => {}
                _ = &mut stopped => {}
            }
            if let Some(shared) = shared.upgrade() {
                shared.end(&id);
            }
        });
        Ok(attachment)
    }

    /// The shell started with command-block integration, or `None` when integration is not
    /// available (no wrapper folder, an unsupported shell, or the wrappers cannot be written).
    fn integrated_shell_command(&self, cwd: &Path) -> Option<CommandBuilder> {
        let dir = self.wrapper_dir.as_deref()?;
        let program = std::env::var_os("SHELL")?;
        shell_integration::write_wrappers(dir).ok()?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let zdotdir = std::env::var_os("ZDOTDIR").map(PathBuf::from);
        let command = shell_integration::integrated_command(
            Path::new(&program),
            dir,
            cwd,
            home.as_deref(),
            zdotdir.as_deref(),
        )?;
        Some(with_terminal_env(command, cwd))
    }

    /// Sends typed bytes to a session's shell.
    pub async fn write(&self, id: &str, data: &[u8]) -> Result<(), TerminalError> {
        self.existing(id)?.write(id, data).await
    }

    /// Changes a session's grid.
    pub async fn resize(&self, id: &str, size: TerminalSize) -> Result<(), TerminalError> {
        self.existing(id)?.resize(id, size).await
    }

    fn existing(&self, id: &str) -> Result<Arc<Session>, TerminalError> {
        self.shared
            .session(id)
            .ok_or_else(|| TerminalError::UnknownSession(id.into()))
    }
}

pub(crate) fn backend(error: impl std::fmt::Display) -> TerminalError {
    TerminalError::Backend(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_does_not_inherit_the_credential_passphrase() {
        let mut command = CommandBuilder::new("sh");
        command.env("FM_CREDENTIALS_PASSPHRASE", "secret");

        let command = with_terminal_env(command, Path::new("."));

        assert_eq!(command.get_env("FM_CREDENTIALS_PASSPHRASE"), None);
    }

    #[test]
    fn a_local_filesystem_location_is_a_host_agnostic_terminal_key() {
        let location = TerminalLocation::parse("file:///projects/foo").unwrap();
        assert_eq!(location.key(), "local:/projects/foo");
    }

    #[test]
    fn an_sftp_location_keys_by_connection_id_and_decoded_remote_path() {
        let connection_id = Uuid::nil();
        let uri = format!("sftp://{connection_id}/home/erik/projects");
        let location = TerminalLocation::parse(&uri).unwrap();
        assert_eq!(
            location.key(),
            format!("ssh:{connection_id}:/home/erik/projects")
        );
    }

    #[test]
    fn an_sftp_location_percent_decodes_awkward_path_segments() {
        let connection_id = Uuid::nil();
        let uri = format!("sftp://{connection_id}/tmp/a%20space");
        let location = TerminalLocation::parse(&uri).unwrap();
        assert_eq!(location.key(), format!("ssh:{connection_id}:/tmp/a space"));
    }

    #[test]
    fn an_sftp_location_with_an_invalid_connection_id_is_unsupported() {
        assert!(matches!(
            TerminalLocation::parse("sftp://not-a-uuid/tmp"),
            Err(TerminalError::UnsupportedLocation)
        ));
    }

    #[test]
    fn an_unknown_scheme_is_unsupported() {
        assert!(matches!(
            TerminalLocation::parse("ftp://host/projects/foo"),
            Err(TerminalError::UnsupportedLocation)
        ));
    }

    /// GUI apps on macOS inherit launchd's minimal `PATH`; only a login shell
    /// reads `.zprofile`/`.profile`, where Homebrew and similar tools add
    /// their directories (e.g. `sccache` for a `rustc-wrapper`).
    #[cfg(unix)]
    #[test]
    fn a_local_shell_starts_as_a_login_shell() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(
            temp.path().join(".profile"),
            "echo login-profile-loaded\nexit 0\n",
        )
        .unwrap();

        let mut command = local_shell_command(temp.path());
        command.env("SHELL", "/bin/sh");
        command.env("HOME", temp.path());
        let pair = native_pty_system()
            .openpty(PtySize::default())
            .expect("open pty");
        let mut child = pair.slave.spawn_command(command).expect("spawn shell");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        // Drain before waiting: on macOS the child cannot finish exiting while
        // its PTY output buffer is unread.
        let mut output = String::new();
        let _ = reader.read_to_string(&mut output);
        child.wait().unwrap();
        drop(pair.master);

        assert!(
            output.contains("login-profile-loaded"),
            "expected a login shell, got {output:?}"
        );
    }

    /// What `command` prints in a PTY, byte for byte.
    #[cfg(unix)]
    fn pty_output(script: &str) -> Vec<u8> {
        let pair = native_pty_system()
            .openpty(PtySize::default())
            .expect("open pty");
        let mut command = CommandBuilder::new("/bin/sh");
        command.args(["-c", script]);
        let mut child = pair.slave.spawn_command(command).expect("spawn shell");
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut output = Vec::new();
        let _ = reader.read_to_end(&mut output);
        child.wait().unwrap();
        output
    }

    /// Why the frontend must not set xterm's `convertEol`: the line discipline already sends
    /// `\r\n` in cooked mode, and a program that switched output processing off (vim, tmux and
    /// other full-screen programs) means a bare line feed: down one row, same column.
    #[cfg(unix)]
    #[test]
    fn a_pty_sends_the_carriage_returns_the_program_wants() {
        assert_eq!(pty_output("printf 'a\\nb'"), b"a\r\nb");
        assert_eq!(pty_output("stty -opost; printf 'a\\nb'"), b"a\nb");
    }

    #[test]
    fn a_local_shell_uses_the_same_terminal_protocol_as_xterm() {
        let command = local_shell_command(&std::env::temp_dir());

        assert_eq!(
            command.get_env("TERM"),
            Some(std::ffi::OsStr::new("xterm-256color"))
        );
        assert_eq!(
            command.get_env("COLORTERM"),
            Some(std::ffi::OsStr::new("truecolor"))
        );
    }
}

#[cfg(all(test, unix))]
mod lifecycle_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Instant;

    const SIZE: TerminalSize = TerminalSize {
        columns: 80,
        rows: 24,
    };

    /// `/bin/sh` running `script` (interactive without one), and everything it prints.
    fn shell(
        registry: &TerminalRegistry,
        folder: &Path,
        key: &str,
        script: Option<&str>,
    ) -> (
        Result<TerminalAttachment, TerminalError>,
        mpsc::Receiver<TerminalEvent>,
    ) {
        let mut command = CommandBuilder::new("/bin/sh");
        match script {
            Some(script) => command.args(["-c", script]),
            None => command.arg("-i"),
        }
        command.cwd(folder);
        let (sender, events) = mpsc::channel();
        let sink: TerminalSink = Box::new(move |event| sender.send(event).is_ok());
        let attachment = registry.start_local(key.into(), command, SIZE, None, sink);
        (attachment, events)
    }

    fn started(
        registry: &TerminalRegistry,
        folder: &Path,
        key: &str,
        script: Option<&str>,
    ) -> (TerminalAttachment, mpsc::Receiver<TerminalEvent>) {
        let (attachment, events) = shell(registry, folder, key, script);
        (attachment.expect("the shell starts"), events)
    }

    fn read_until(events: &mpsc::Receiver<TerminalEvent>, text: &str) -> String {
        let mut seen = String::new();
        while !seen.contains(text) {
            match events.recv_timeout(Duration::from_secs(20)) {
                Ok(TerminalEvent::Output(bytes)) => seen.push_str(&String::from_utf8_lossy(&bytes)),
                other => panic!("waiting for {text:?} after {seen:?}: {other:?}"),
            }
        }
        seen
    }

    fn eventually(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether the process exists, as a zombie too.
    fn exists(pid: &str) -> bool {
        std::process::Command::new("kill")
            .args(["-0", pid])
            .stderr(std::process::Stdio::null())
            .status()
            .expect("kill runs")
            .success()
    }

    fn block_on<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    #[test]
    fn close_kills_and_reaps_the_child() {
        let folder = tempfile::tempdir().unwrap();
        let registry = TerminalRegistry::default();
        let script = "trap '' HUP; echo pid=$$; while :; do sleep 1; done";
        let (attachment, events) = started(&registry, folder.path(), "a", Some(script));
        let seen = read_until(&events, "\r\n");
        let pid = seen.trim().trim_start_matches("pid=").to_owned();
        assert!(exists(&pid));

        assert!(registry.close(&attachment.session));
        eventually("the child is gone", || !exists(&pid));
    }

    #[test]
    fn close_does_not_run_a_half_typed_command() {
        let folder = tempfile::tempdir().unwrap();
        let registry = TerminalRegistry::default();
        let (attachment, events) = started(&registry, folder.path(), "a", None);
        block_on(registry.write(&attachment.session, b"echo ready\n")).unwrap();
        read_until(&events, "ready\r\n");
        block_on(registry.write(&attachment.session, b"touch marker")).unwrap();
        read_until(&events, "touch marker");

        registry.close(&attachment.session);
        std::thread::sleep(Duration::from_secs(1));
        assert!(!folder.path().join("marker").exists());
    }

    #[test]
    fn a_shell_that_does_not_read_blocks_neither_the_writer_nor_the_registry() {
        let folder = tempfile::tempdir().unwrap();
        let registry = Arc::new(TerminalRegistry::default());
        let script = "stty raw -echo; echo ready; exec sleep 60";
        let (attachment, events) = started(&registry, folder.path(), "a", Some(script));
        read_until(&events, "ready");

        let (done, finished) = mpsc::channel();
        let worker = Arc::clone(&registry);
        let id = attachment.session.clone();
        std::thread::spawn(move || {
            let paste = vec![b'x'; 1024 * 1024];
            let refused = (0..16).any(|_| {
                matches!(
                    block_on(worker.write(&id, &paste)),
                    Err(TerminalError::InputOverflow)
                )
            });
            worker.close(&id);
            done.send(refused).unwrap();
        });
        assert!(
            finished
                .recv_timeout(Duration::from_secs(20))
                .expect("writing returns"),
            "the backlog is bounded"
        );
    }

    #[test]
    fn every_shell_has_its_own_id_and_every_view_hears_it_closed() {
        let folder = tempfile::tempdir().unwrap();
        let registry = TerminalRegistry::default();
        let (first, events) = started(&registry, folder.path(), "a", None);
        let (sender, other) = mpsc::channel();
        let session = registry.existing(&first.session).unwrap();
        assert!(
            session
                .attach(Box::new(move |event| sender.send(event).is_ok()), None)
                .is_ok()
        );

        registry.close(&first.session);
        for view in [events, other] {
            assert!(
                view.iter()
                    .any(|event| matches!(event, TerminalEvent::Exited))
            );
        }
        let (second, _events) = started(&registry, folder.path(), "a", None);
        assert_ne!(first.session, second.session);
        assert!(matches!(
            block_on(registry.write(&first.session, b"x")),
            Err(TerminalError::UnknownSession(_))
        ));
    }

    #[test]
    fn a_shell_that_exits_at_once_is_not_kept() {
        let folder = tempfile::tempdir().unwrap();
        let registry = TerminalRegistry::default();
        for _ in 0..20 {
            let (attachment, _events) = started(&registry, folder.path(), "a", Some("true"));
            eventually("the session is forgotten", || {
                registry.existing(&attachment.session).is_err()
            });
        }
    }

    #[test]
    fn a_replay_neither_repeats_nor_loses_live_output() {
        let folder = tempfile::tempdir().unwrap();
        let registry = TerminalRegistry::default();
        let script = "i=0; while [ $i -lt 3000 ]; do echo line-$i.; i=$((i+1)); done; sleep 60";
        let (attachment, events) = started(&registry, folder.path(), "a", Some(script));
        read_until(&events, "line-100.");
        let (sender, late) = mpsc::channel();
        let session = registry.existing(&attachment.session).unwrap();
        assert!(
            session
                .attach(Box::new(move |event| sender.send(event).is_ok()), None)
                .is_ok()
        );
        let seen = read_until(&late, "line-2999.");
        let lines: Vec<&str> = seen.split_whitespace().collect();
        let expected: Vec<String> = (0..3000).map(|i| format!("line-{i}.")).collect();
        assert_eq!(lines, expected);
    }

    #[test]
    fn the_number_of_shells_is_limited_and_unattended_idle_ones_are_ended() {
        let folder = tempfile::tempdir().unwrap();
        let registry = TerminalRegistry::default().with_limits(TerminalLimits {
            max_sessions: 1,
            idle_timeout: Duration::from_secs(2),
        });
        let (first, _events) = started(&registry, folder.path(), "a", None);
        let (refused, _refused_events) = shell(&registry, folder.path(), "b", None);
        assert!(matches!(refused, Err(TerminalError::TooManyShells)));

        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(registry.reap_idle(), 0, "a viewed shell stays");
        registry.detach(&first);
        assert_eq!(registry.reap_idle(), 0, "it has only just been left");
        eventually("the idle shell is ended", || {
            registry.existing(&first.session).is_err()
        });
    }

    #[test]
    fn closing_by_owner_ends_the_shells_that_owner_saw() {
        let folder = tempfile::tempdir().unwrap();
        let registry = TerminalRegistry::default();
        let owner = Uuid::new_v4();
        let (mine, _a) = started(&registry, folder.path(), "a", None);
        let (other, _b) = started(&registry, folder.path(), "b", None);
        let session = registry.existing(&mine.session).unwrap();
        assert!(session.attach(Box::new(|_| true), Some(owner)).is_ok());

        assert_eq!(registry.close_owned_by(owner), 1);
        assert!(registry.existing(&mine.session).is_err());
        assert!(registry.existing(&other.session).is_ok());
    }
}

#[cfg(test)]
mod shell_name_tests {
    use super::shell_name_from;

    #[test]
    fn the_shell_is_named_by_its_program_basename() {
        assert_eq!(shell_name_from(Some("/bin/zsh")), "zsh");
        assert_eq!(shell_name_from(Some("/opt/homebrew/bin/fish")), "fish");
        assert_eq!(shell_name_from(Some("")), "unknown");
        assert_eq!(shell_name_from(None), "unknown");
    }
}
