//! Persistent, location-keyed PTY sessions for the embedded terminal drawer
//! (task 0126), extended to locations backed by an SSH connection (task
//! 0105): a `file:` location spawns a local shell via `portable-pty`, while
//! a `sftp:` location drives a real remote PTY over `fm-application`'s
//! [`FileManagerService::open_remote_shell`] instead.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::shell_integration;
use fm_application::{FileManagerService, RemoteShellChannel, RemoteShellEvent, RemoteShellWriter};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use uuid::Uuid;

/// Where a session's events go. Returns `false` once the listener is gone, which drops it.
pub type TerminalSink = Box<dyn Fn(TerminalEvent) -> bool + Send>;

/// The most output kept per session to replay into a view that attaches later.
const HISTORY_LIMIT: usize = 4 * 1024 * 1024;

/// A terminal grid in character cells.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalSize {
    /// Width in cells.
    pub columns: u16,
    /// Height in cells.
    pub rows: u16,
}

impl TerminalSize {
    fn pty(self) -> PtySize {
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

enum SessionBackend {
    Local {
        master: Box<dyn MasterPty + Send>,
        writer: Box<dyn Write + Send>,
        _child: Box<dyn portable_pty::Child + Send + Sync>,
    },
    Remote {
        writer: RemoteShellWriter,
    },
}

struct Session {
    /// Identifies this session even after a later one reuses its key, so an exiting reader only
    /// removes the session it was reading.
    id: Uuid,
    backend: SessionBackend,
    subscribers: Arc<Mutex<Vec<TerminalSink>>>,
    history: Arc<Mutex<Vec<u8>>>,
}

/// What happened when [`TerminalRegistry::reuse_existing`] looked up a key.
enum ReuseOutcome {
    /// No session yet; the sink comes back for the new one.
    NotFound(TerminalSink),
    /// A local session was found, subscribed and resized synchronously.
    ReusedLocal,
    /// A remote session was found and subscribed; its resize still needs an
    /// async round trip, left to the caller.
    ReusedRemote(RemoteShellWriter),
}

/// Owns one live terminal session per backing location, independent of UI
/// panes.
///
/// `sessions` is `Arc`-wrapped so the background reader (a thread for a
/// local PTY, a tokio task for a remote SSH channel) can remove its own
/// entry once the process/channel ends - without this, a location whose
/// remote connection dropped would keep matching [`Self::reuse_existing`]
/// forever, reusing a permanently dead writer instead of genuinely
/// reconnecting on the next open (task 0105's "surfaces a clear
/// disconnected state" acceptance criterion needs a real redial path, not
/// just a UI message).
#[derive(Default)]
pub struct TerminalRegistry {
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    /// Folder for the shell-integration wrapper files (task 0333). `None` disables integration.
    wrapper_dir: Option<PathBuf>,
}

impl TerminalRegistry {
    /// A registry whose new local shells may be started with command-block integration, using
    /// wrapper files kept in `wrapper_dir`.
    pub fn with_wrapper_dir(wrapper_dir: PathBuf) -> Self {
        Self {
            sessions: Arc::default(),
            wrapper_dir: Some(wrapper_dir),
        }
    }

    /// Ends one session and its shell. Returns whether a session with that id existed.
    pub fn close(&self, id: &str) -> bool {
        self.sessions
            .lock()
            .expect("terminal registry poisoned")
            .remove(id)
            .is_some()
    }

    /// Opens (or reuses) the terminal session for `location_uri`, dispatching
    /// to a local PTY (`native_path` must be `Some`) or a remote SSH shell
    /// channel (opened through `service`, task 0105) depending on the
    /// location's scheme.
    pub async fn open(
        &self,
        service: &FileManagerService,
        location_uri: &str,
        native_path: Option<&Path>,
        size: TerminalSize,
        shell_integration: bool,
        sink: TerminalSink,
    ) -> Result<String, TerminalError> {
        let location = TerminalLocation::parse(location_uri)?;
        let key = location.key();

        let sink = match self.reuse_existing(&key, size, sink)? {
            ReuseOutcome::ReusedLocal => return Ok(key),
            ReuseOutcome::ReusedRemote(writer) => {
                writer
                    .resize(u32::from(size.columns), u32::from(size.rows))
                    .await
                    .map_err(backend)?;
                return Ok(key);
            }
            ReuseOutcome::NotFound(sink) => sink,
        };

        match location {
            TerminalLocation::Local(_) => {
                let cwd = native_path.ok_or(TerminalError::UnsupportedLocation)?;
                self.open_local(key, cwd, size, shell_integration, sink)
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
                        size.columns,
                        size.rows,
                    )
                    .await
                    .map_err(|error| TerminalError::Backend(error.to_string()))?;
                self.open_remote(key, remote_channel, shell_integration, sink)
            }
        }
    }

    /// If a session already exists for `key`, replays its history into
    /// `sink`, subscribes it, and reports which backend it is (a local
    /// session is resized synchronously here; a remote one still needs an
    /// async resize the caller performs).
    fn reuse_existing(
        &self,
        key: &str,
        size: TerminalSize,
        sink: TerminalSink,
    ) -> Result<ReuseOutcome, TerminalError> {
        let mut sessions = self.sessions.lock().expect("terminal registry poisoned");
        let Some(session) = sessions.get_mut(key) else {
            return Ok(ReuseOutcome::NotFound(sink));
        };
        let history = session
            .history
            .lock()
            .expect("terminal history poisoned")
            .clone();
        if !history.is_empty() {
            let _ = sink(TerminalEvent::Output(history));
        }
        session
            .subscribers
            .lock()
            .expect("terminal subscribers poisoned")
            .push(sink);
        match &session.backend {
            SessionBackend::Local { master, .. } => {
                master.resize(size.pty()).map_err(backend)?;
                Ok(ReuseOutcome::ReusedLocal)
            }
            SessionBackend::Remote { writer } => Ok(ReuseOutcome::ReusedRemote(writer.clone())),
        }
    }

    fn open_local(
        &self,
        key: String,
        cwd: &Path,
        size: TerminalSize,
        shell_integration: bool,
        sink: TerminalSink,
    ) -> Result<String, TerminalError> {
        let pair = native_pty_system().openpty(size.pty()).map_err(backend)?;
        let command = if shell_integration {
            self.integrated_shell_command(cwd)
                .or_else(|| windows_cmd_command(cwd))
                .unwrap_or_else(|| local_shell_command(cwd))
        } else {
            local_shell_command(cwd)
        };
        let child = pair.slave.spawn_command(command).map_err(backend)?;
        let writer = pair.master.take_writer().map_err(backend)?;
        let mut reader = pair.master.try_clone_reader().map_err(backend)?;
        let subscribers = Arc::new(Mutex::new(vec![sink]));
        let history = Arc::new(Mutex::new(Vec::new()));
        let thread_subscribers = Arc::clone(&subscribers);
        let thread_history = Arc::clone(&history);
        let cleanup_sessions = Arc::clone(&self.sessions);
        let cleanup_key = key.clone();
        let session_id = Uuid::new_v4();
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        record_and_broadcast(&thread_history, &thread_subscribers, &buffer[..read]);
                    }
                }
            }
            broadcast_exit(&thread_subscribers);
            remove_if_current(&cleanup_sessions, &cleanup_key, session_id);
        });
        self.sessions
            .lock()
            .expect("terminal registry poisoned")
            .insert(
                key.clone(),
                Session {
                    id: session_id,
                    backend: SessionBackend::Local {
                        master: pair.master,
                        writer,
                        _child: child,
                    },
                    subscribers,
                    history,
                },
            );
        Ok(key)
    }

    fn open_remote(
        &self,
        key: String,
        remote_channel: RemoteShellChannel,
        shell_integration: bool,
        sink: TerminalSink,
    ) -> Result<String, TerminalError> {
        let RemoteShellChannel { mut reader, writer } = remote_channel;
        let hook_writer = writer.clone();
        let subscribers = Arc::new(Mutex::new(vec![sink]));
        let history = Arc::new(Mutex::new(Vec::new()));
        let thread_subscribers = Arc::clone(&subscribers);
        let thread_history = Arc::clone(&history);
        let cleanup_sessions = Arc::clone(&self.sessions);
        let cleanup_key = key.clone();
        let session_id = Uuid::new_v4();
        tokio::spawn(async move {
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
                            record_and_broadcast(
                                &thread_history,
                                &thread_subscribers,
                                shell_integration::HIDE_ECHO,
                            );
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
                record_and_broadcast(&thread_history, &thread_subscribers, &bytes);
            }
            broadcast_exit(&thread_subscribers);
            remove_if_current(&cleanup_sessions, &cleanup_key, session_id);
        });
        self.sessions
            .lock()
            .expect("terminal registry poisoned")
            .insert(
                key.clone(),
                Session {
                    id: session_id,
                    backend: SessionBackend::Remote { writer },
                    subscribers,
                    history,
                },
            );
        Ok(key)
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
        let remote_writer = {
            let mut sessions = self.sessions.lock().expect("terminal registry poisoned");
            let session = sessions
                .get_mut(id)
                .ok_or_else(|| TerminalError::UnknownSession(id.into()))?;
            match &mut session.backend {
                SessionBackend::Local { writer, .. } => {
                    writer
                        .write_all(data)
                        .and_then(|_| writer.flush())
                        .map_err(backend)?;
                    None
                }
                SessionBackend::Remote { writer } => Some(writer.clone()),
            }
        };
        if let Some(writer) = remote_writer {
            writer.write(data).await.map_err(backend)?;
        }
        Ok(())
    }

    /// Changes a session's grid.
    pub async fn resize(&self, id: &str, size: TerminalSize) -> Result<(), TerminalError> {
        let remote_writer = {
            let sessions = self.sessions.lock().expect("terminal registry poisoned");
            let session = sessions
                .get(id)
                .ok_or_else(|| TerminalError::UnknownSession(id.into()))?;
            match &session.backend {
                SessionBackend::Local { master, .. } => {
                    master.resize(size.pty()).map_err(backend)?;
                    None
                }
                SessionBackend::Remote { writer } => Some(writer.clone()),
            }
        };
        if let Some(writer) = remote_writer {
            writer
                .resize(u32::from(size.columns), u32::from(size.rows))
                .await
                .map_err(backend)?;
        }
        Ok(())
    }
}

/// Removes the session under `key` only when it is still the session `id`: a closed session's
/// reader must not remove a newer session that reused the same location.
fn remove_if_current(sessions: &Mutex<HashMap<String, Session>>, key: &str, id: Uuid) {
    let mut sessions = sessions.lock().expect("terminal registry poisoned");
    if sessions.get(key).is_some_and(|session| session.id == id) {
        sessions.remove(key);
    }
}

fn record_and_broadcast(
    history: &Mutex<Vec<u8>>,
    subscribers: &Mutex<Vec<TerminalSink>>,
    bytes: &[u8],
) {
    append_history(
        &mut history.lock().expect("terminal history poisoned"),
        bytes,
    );
    let mut listeners = subscribers.lock().expect("terminal subscribers poisoned");
    listeners.retain(|listener| listener(TerminalEvent::Output(bytes.to_vec())));
}

/// Keeps the newest [`HISTORY_LIMIT`] bytes, cutting after a line feed so the replay does not
/// start inside an escape sequence or a UTF-8 character.
fn append_history(history: &mut Vec<u8>, bytes: &[u8]) {
    history.extend_from_slice(bytes);
    let Some(excess) = history.len().checked_sub(HISTORY_LIMIT) else {
        return;
    };
    let cut = history[excess..]
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(excess, |offset| excess + offset + 1);
    history.drain(..cut);
}

fn broadcast_exit(subscribers: &Mutex<Vec<TerminalSink>>) {
    let mut listeners = subscribers.lock().expect("terminal subscribers poisoned");
    listeners.retain(|listener| listener(TerminalEvent::Exited));
}

fn backend(error: impl std::fmt::Display) -> TerminalError {
    TerminalError::Backend(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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

#[cfg(test)]
mod history_tests {
    use super::{HISTORY_LIMIT, append_history};

    #[test]
    fn history_is_bounded_and_cut_at_a_line_start() {
        let mut history = Vec::new();
        let line = b"0123456789abcde\n";
        for _ in 0..(HISTORY_LIMIT / line.len() + 100) {
            append_history(&mut history, line);
        }
        assert!(history.len() <= HISTORY_LIMIT);
        assert!(history.starts_with(b"0123"));
        assert!(history.ends_with(line));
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
