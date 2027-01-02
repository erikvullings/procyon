//! The operating-system sandbox of commands the assistant runs (task 0476).
//!
//! A command runs as the person, so the permission policy is the only thing between a mistaken or
//! manipulated command and their files. The sandbox adds a second wall: the command may write only
//! in the working folder and the temp folder, cannot see credential folders, and has no network
//! unless the call asks for it. It can also not change the git configuration and hooks of the
//! folder, reach the terminal, or give orders to the person's other programs over their sockets
//! (macOS and Linux). macOS uses Seatbelt (`sandbox-exec`), Linux bubblewrap (`bwrap`)
//! when it is installed. Windows uses an AppContainer, which the host turns on by being its own
//! helper ([`run_helper`]). Elsewhere there is no sandbox, and that is reported, not hidden.
//!
//! Hosts build a [`SandboxProfile`] (for example [`SandboxProfile::for_workspace`]), find the
//! mechanism with [`mechanism`] and turn a command into a sandboxed one with [`wrap`].
//!
//! The profile text and the bubblewrap arguments are built by plain functions, so they are tested
//! on every platform; running a command through them is tested where the mechanism exists.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::SandboxProfile;
use crate::paths::{is_secret_name, secret_path_pattern, shared_template_pattern};

mod app_container;
mod git;
mod sockets;
pub use app_container::{HELPER_ARG, NOT_SANDBOXED, plain_path, run_helper};
use git::GitControl;
use sockets::Places;

/// How commands can be sandboxed on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mechanism {
    /// `/usr/bin/sandbox-exec` with a Seatbelt profile.
    Seatbelt,
    /// `bwrap` at this path.
    Bubblewrap(PathBuf),
    /// A Windows AppContainer, set up by the helper at this path: a program that calls
    /// [`run_helper`] first thing. [`mechanism`] never returns it, since only the host knows that
    /// it does so.
    AppContainer(PathBuf),
    /// Neither; the reason, for the person and the model.
    Unavailable(&'static str),
}

impl Mechanism {
    /// Whether commands can run sandboxed.
    pub fn is_available(&self) -> bool {
        !matches!(self, Self::Unavailable(_))
    }
}

/// What this computer offers, found once.
pub fn mechanism() -> &'static Mechanism {
    static FOUND: OnceLock<Mechanism> = OnceLock::new();
    FOUND.get_or_init(detect)
}

fn detect() -> Mechanism {
    if cfg!(target_os = "macos") {
        return if Path::new("/usr/bin/sandbox-exec").is_file() {
            Mechanism::Seatbelt
        } else {
            Mechanism::Unavailable("sandbox-exec is missing")
        };
    }
    if cfg!(target_os = "linux") {
        return match find_on_path("bwrap") {
            Some(path) if bubblewrap_works(&path) => Mechanism::Bubblewrap(path),
            Some(_) => Mechanism::Unavailable(
                "bubblewrap (bwrap) is installed but cannot start a sandbox here (are \
                 unprivileged user namespaces disabled?)",
            ),
            None => Mechanism::Unavailable("bubblewrap (bwrap) is not installed"),
        };
    }
    Mechanism::Unavailable("this system has no command sandbox yet")
}

/// Whether `bwrap` can set up the sandbox of this module: some systems install it but forbid the
/// user namespaces it needs, and every command would then fail.
fn bubblewrap_works(program: &Path) -> bool {
    Command::new(program)
        .args([
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--unshare-net",
            "--",
            "true",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join(program))
        .find(|candidate| candidate.is_file())
}

/// `path` as the kernel sees it: symlinks resolved (`/tmp` is `/private/tmp` on macOS), because a
/// profile names real locations. A path that does not exist is kept as it is.
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The Seatbelt profile for `profile`. Later rules win, so the denials come last.
pub fn seatbelt_profile(profile: &SandboxProfile) -> String {
    let exact = |path: &Path| {
        let text = path.to_string_lossy();
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
    };
    let quoted = |path: &Path| exact(&real(path));
    let mut text = String::from(
        "(version 1)\n\
         (deny default)\n\
         (allow process-exec)\n\
         (allow process-fork)\n\
         (allow signal (target self))\n\
         (allow sysctl-read)\n\
         (allow mach-lookup)\n\
         (allow ipc-posix-shm)\n\
         (allow file-read*)\n\
         (allow file-ioctl)\n\
         (allow file-write*\n\
         \x20 (literal \"/dev/null\") (literal \"/dev/dtracehelper\")\n\
         \x20 (regex #\"^/dev/fd/\"))\n",
    );
    for folder in &profile.writable {
        text.push_str(&format!(
            "(allow file-write* (subpath {}))\n",
            quoted(folder)
        ));
    }
    if profile.network {
        // Not the sockets of the person's other programs (Docker, tmux), which would do anything
        // for the command; names are looked up over one.
        text.push_str(
            "(allow network*)\n\
             (deny network-outbound (remote unix-socket))\n\
             (allow network-outbound (literal \"/private/var/run/mDNSResponder\"))\n",
        );
        for folder in &profile.writable {
            text.push_str(&format!(
                "(allow network-outbound (subpath {}))\n",
                quoted(folder)
            ));
        }
    }
    // A command on the terminal could draw over a question to the person, or read their answer.
    text.push_str(
        "(deny file-read-data file-write*\n\
         \x20 (literal \"/dev/tty\") (regex #\"^/dev/ttys[0-9]+$\"))\n",
    );
    for control in profile
        .writable
        .iter()
        .map(|folder| GitControl::of(&real(folder)))
    {
        if let Some(entry) = &control.entry {
            text.push_str(&format!("(deny file-write* (literal {}))\n", exact(entry)));
        }
        for path in &control.fixed {
            text.push_str(&format!(
                "(deny file-write* file-link (subpath {}))\n",
                exact(path)
            ));
        }
    }
    // Also every place a file or its folder could be moved to and read from.
    let by_name = profile.secrets_in.iter().chain(
        profile
            .writable
            .iter()
            .filter(|_| !profile.secrets_in.is_empty()),
    );
    for folder in by_name {
        // Only the content: listing and `git status` still see that the file is there.
        let inside = format!("(subpath {})", quoted(folder));
        let named = |pattern: String| {
            format!("(require-all {inside} (vnode-type REGULAR-FILE) (regex #\"{pattern}\"))")
        };
        text.push_str(&format!(
            "(deny file-read-data file-write* file-link {})\n\
             (allow file-read-data {})\n",
            named(secret_path_pattern()),
            named(shared_template_pattern())
        ));
    }
    for folder in &profile.denied {
        text.push_str(&format!(
            "(deny file-read* file-write* (subpath {}))\n",
            quoted(folder)
        ));
    }
    text
}

/// The arguments of `bwrap` that run `command` under `profile`: the whole file system read-only,
/// the writable folders bound read-write except their git configuration and hooks, credential
/// folders and the sockets of the person's other programs hidden, and the network namespace
/// unshared unless the profile allows the network.
pub fn bubblewrap_args(profile: &SandboxProfile, command: &Command) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]
        .into_iter()
        .map(OsString::from)
        .collect();
    let sockets = Places::here();
    sockets.hide_runtime_folders(&mut args);
    for folder in &profile.writable {
        let folder = real(folder);
        args.extend(["--bind".into(), folder.clone().into(), folder.into()]);
    }
    sockets.hide_sockets(&profile.writable, &mut args);
    for folder in &profile.writable {
        keep_git(&mut args, &GitControl::of(&real(folder)));
    }
    for denied in &profile.denied {
        if denied.is_dir() {
            args.extend(["--tmpfs".into(), real(denied).into()]);
        } else if denied.is_file() {
            hide_file(&mut args, denied);
        }
    }
    for folder in &profile.secrets_in {
        for file in secret_files(folder) {
            hide_file(&mut args, &file);
        }
    }
    if !profile.network {
        args.push("--unshare-net".into());
    }
    // With a process namespace of its own, killing `bwrap` ends everything the command started,
    // which its new session would otherwise keep out of reach.
    args.extend([
        "--die-with-parent".into(),
        "--new-session".into(),
        "--unshare-pid".into(),
    ]);
    args.push("--".into());
    args.push(command.get_program().to_owned());
    args.extend(command.get_args().map(ToOwned::to_owned));
    args
}

/// Lets the command read but not change what makes git run programs.
fn keep_git(args: &mut Vec<OsString>, control: &GitControl) {
    let bind = |args: &mut Vec<OsString>, how: &str, path: &Path| {
        args.extend([how.into(), path.into(), path.into()]);
    };
    // A folder that is a mount of its own cannot be moved away.
    if let Some(entry) = control.entry.as_deref().filter(|entry| entry.is_dir()) {
        bind(args, "--bind", &real(entry));
    }
    for path in &control.fixed {
        if path.exists() {
            bind(args, "--ro-bind", path);
        } else if path.ends_with("hooks") {
            // Nothing to protect yet, but one could be added: an empty folder that stays so.
            args.extend([
                "--tmpfs".into(),
                path.into(),
                "--remount-ro".into(),
                path.into(),
            ]);
        }
    }
}

/// Makes `file` read as empty and refuse changes.
fn hide_file(args: &mut Vec<OsString>, file: &Path) {
    args.extend(["--ro-bind".into(), "/dev/null".into(), real(file).into()]);
}

/// Most folder entries looked at for secret files, and most of them hidden.
const MAX_SECRET_SEARCH: usize = 50_000;
const MAX_SECRET_FILES: usize = 500;
/// Folders not looked into: large, and filled by tools rather than by the person.
const UNSEARCHED: &[&str] = &[".git", "node_modules", "target"];

/// The secret-named files under `folder` as it stands now; links are not followed.
fn secret_files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = std::collections::VecDeque::from([folder.to_path_buf()]);
    let mut seen = 0;
    while let Some(next) = waiting.pop_front() {
        let Ok(entries) = std::fs::read_dir(next) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_SECRET_SEARCH || found.len() >= MAX_SECRET_FILES {
                return found;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && !UNSEARCHED.contains(&name) => {
                    waiting.push_back(entry.path());
                }
                Ok(kind) if kind.is_file() && is_secret_name(name) => found.push(entry.path()),
                _ => {}
            }
        }
    }
    found
}

/// `command` wrapped so it runs under `profile`, or why it cannot be.
pub fn wrap(
    profile: &SandboxProfile,
    command: &Command,
    mechanism: &Mechanism,
) -> Result<Command, &'static str> {
    match mechanism {
        Mechanism::Seatbelt => {
            let mut wrapped = Command::new("/usr/bin/sandbox-exec");
            wrapped
                .arg("-p")
                .arg(seatbelt_profile(profile))
                .arg(command.get_program())
                .args(command.get_args());
            Ok(wrapped)
        }
        Mechanism::Bubblewrap(program) => {
            let mut wrapped = Command::new(program);
            wrapped.args(bubblewrap_args(profile, command));
            Ok(wrapped)
        }
        Mechanism::AppContainer(helper) => {
            Ok(app_container::helper_command(helper, profile, command))
        }
        Mechanism::Unavailable(reason) => Err(reason),
    }
}

/// What the model is told when a sandboxed command failed in a way a sandbox causes.
const REFUSAL_HINT: &str = "\nThe command ran in a sandbox: it can write only in the working \
     folder and the temp folder (not the git configuration and hooks), cannot read credential \
     folders and has no network. If it was \
     refused something it must do, call exec again with `network` (to download or call a server) \
     or `unsandboxed` (to run as the person); say why in `explanation`, because the person is asked.";

/// The note to append to the output of a failed sandboxed command when `output` looks like a
/// refusal by the sandbox (a denied write, no network), else the empty string. It tells the model
/// the two ways out, both of which ask the person.
pub fn refusal_hint(output: &str) -> &'static str {
    const REFUSALS: &[&str] = &[
        "operation not permitted",
        "permission denied",
        "read-only file system",
        "access is denied",
        "could not resolve host",
        "network is unreachable",
        "name or service not known",
        "temporary failure in name resolution",
    ];
    let output = output.to_lowercase();
    if REFUSALS.iter().any(|refusal| output.contains(refusal)) {
        REFUSAL_HINT
    } else {
        ""
    }
}

#[cfg(test)]
mod tests;
