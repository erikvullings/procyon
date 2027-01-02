//! Programs of the person that take orders over a Unix socket: the session bus (`systemd-run
//! --user`), Docker, tmux, the X server, an SSH agent. Connecting needs no write access and no
//! network, so a sandboxed command could have any of them do its work outside. Bubblewrap hides
//! the ones found here; Seatbelt refuses the connection itself.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Variables that name such a socket, as a path or an address.
const NAMING: [&str; 6] = [
    "SSH_AUTH_SOCK",
    "DBUS_SESSION_BUS_ADDRESS",
    "DOCKER_HOST",
    "CONTAINER_HOST",
    "TMUX",
    "VSCODE_IPC_HOOK_CLI",
];
/// Folders in the temp folder that hold such sockets, by the start of their name.
const IN_TEMP: [&str; 3] = ["tmux-", "ssh-", ".X11-unix"];
/// Sockets in `/run` that only look up names, which a command with network needs.
const LOOKUPS: [&str; 2] = ["systemd/resolve", "nscd"];
/// How much of `/run` is looked through.
const MAX_DEPTH: usize = 4;
const MAX_ENTRIES: usize = 10_000;

/// Where the sockets are looked for.
pub(super) struct Places {
    pub(super) run: PathBuf,
    pub(super) temp: PathBuf,
    /// The sockets the environment names.
    pub(super) named: Vec<PathBuf>,
}

impl Places {
    /// Those of this computer.
    pub(super) fn here() -> Self {
        Self {
            run: "/run".into(),
            temp: "/tmp".into(),
            named: NAMING
                .iter()
                .filter_map(|name| std::env::var(name).ok())
                .filter_map(|value| path_in(&value))
                .collect(),
        }
    }

    /// The person's runtime folders, emptied before the writable folders are bound: one of those
    /// may lie in them.
    pub(super) fn hide_runtime_folders(&self, args: &mut Vec<OsString>) {
        let users = self.run.join("user");
        if users.is_dir() {
            args.extend(["--tmpfs".into(), users.into()]);
        }
    }

    /// The sockets elsewhere, hidden after the writable folders are bound: they may lie in those.
    pub(super) fn hide_sockets(&self, writable: &[PathBuf], args: &mut Vec<OsString>) {
        let in_temp = std::fs::read_dir(&self.temp)
            .into_iter()
            .flatten()
            .flatten();
        for folder in in_temp.map(|entry| entry.path()).filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| IN_TEMP.iter().any(|start| name.starts_with(start)))
        }) {
            let holds_sockets = std::fs::read_dir(&folder)
                .into_iter()
                .flatten()
                .flatten()
                .any(|entry| is_socket(&entry.path()));
            let in_use = writable
                .iter()
                .any(|writable| super::real(writable).starts_with(super::real(&folder)));
            if holds_sockets && !in_use {
                args.extend(["--tmpfs".into(), super::real(&folder).into()]);
            }
        }
        let under_users = super::real(&self.run.join("user"));
        let under_temp = super::real(&self.temp);
        let named = self
            .named
            .iter()
            .map(|path| super::real(path))
            .filter(|path| {
                is_socket(path)
                && !path.starts_with(&under_users)
                // Its folder was emptied above.
                && !path
                    .strip_prefix(&under_temp)
                    .is_ok_and(|rest| {
                        rest.to_str()
                            .is_some_and(|rest| IN_TEMP.iter().any(|start| rest.starts_with(start)))
                    })
            });
        for socket in named.chain(sockets_in(&self.run)) {
            super::hide_file(args, &socket);
        }
    }
}

/// The path in `unix:path=/run/bus,guid=1`, `unix:///run/docker.sock` or `/tmp/tmux-1/default,2,0`.
fn path_in(value: &str) -> Option<PathBuf> {
    let value = value
        .strip_prefix("unix:path=")
        .or_else(|| value.strip_prefix("unix://"))
        .unwrap_or(value);
    let path = value.split([',', ';']).next().unwrap_or_default();
    path.starts_with('/').then(|| PathBuf::from(path))
}

/// The sockets under `run`, but not those of its `user` folder; links are not followed.
fn sockets_in(run: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = vec![(run.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((next, depth)) = waiting.pop() {
        for entry in std::fs::read_dir(next).into_iter().flatten().flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                return found;
            }
            let path = entry.path();
            let skipped = path.strip_prefix(run).is_ok_and(|rest| {
                rest == Path::new("user") || LOOKUPS.iter().any(|lookup| rest == Path::new(lookup))
            });
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && !skipped && depth < MAX_DEPTH => {
                    waiting.push((path, depth + 1));
                }
                Ok(kind) if !kind.is_symlink() && is_socket(&path) => found.push(path),
                _ => {}
            }
        }
    }
    found
}

#[cfg(unix)]
fn is_socket(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt as _;
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_socket())
}

#[cfg(not(unix))]
fn is_socket(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_names_a_socket_as_a_path_or_an_address() {
        for (value, path) in [
            ("unix:path=/run/user/1/bus,guid=ab", Some("/run/user/1/bus")),
            ("unix:///var/run/docker.sock", Some("/var/run/docker.sock")),
            ("/tmp/tmux-1/default,42,0", Some("/tmp/tmux-1/default")),
            ("unix:abstract=/tmp/dbus-x", None),
            ("tcp://127.0.0.1:2375", None),
            ("", None),
        ] {
            assert_eq!(path_in(value), path.map(PathBuf::from), "{value}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_sockets_of_the_persons_programs_are_hidden() {
        use std::os::unix::net::UnixListener;
        // Short, because a socket's path may be: some systems allow about 100 bytes.
        let root = tempfile::Builder::new()
            .prefix("s")
            .tempdir_in("/tmp")
            .unwrap();
        let root = root.path().canonicalize().unwrap();
        let (run, temp) = (root.join("run"), root.join("t"));
        for folder in [
            "run/user/1",
            "run/systemd/resolve",
            "run/d",
            "t/tmux-1",
            "t/ssh-notes",
        ] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let sockets = [
            "run/user/1/bus",
            "run/systemd/resolve/io",
            "run/d/docker",
            "t/tmux-1/default",
            "t/agent",
        ];
        let _open: Vec<UnixListener> = sockets
            .iter()
            .map(|path| UnixListener::bind(root.join(path)).unwrap())
            .collect();
        let places = Places {
            run: run.clone(),
            temp: temp.clone(),
            named: vec![
                temp.join("agent"),
                temp.join("tmux-1/default"),
                temp.join("gone"),
            ],
        };
        let mut args = Vec::new();
        places.hide_runtime_folders(&mut args);
        places.hide_sockets(&[], &mut args);
        let args: Vec<String> = args
            .iter()
            .map(|arg| arg.to_string_lossy().replace(&*root.to_string_lossy(), ""))
            .collect();
        assert_eq!(
            args.join(" "),
            "--tmpfs /run/user --tmpfs /t/tmux-1 --ro-bind /dev/null /t/agent \
             --ro-bind /dev/null /run/d/docker"
        );
    }
}
