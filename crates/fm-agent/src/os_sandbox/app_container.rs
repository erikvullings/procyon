//! The Windows sandbox: a command runs in an AppContainer, a process identity that can touch only
//! what was granted to it. Windows has no program like `sandbox-exec` to wrap a command in, so
//! the host is its own wrapper: [`super::wrap`] starts the host again with [`HELPER_ARG`], and
//! [`run_helper`], called first thing by the host, sets the container up and runs the command.
//!
//! What the command gets: write access to the writable folders (an access entry for the container
//! is added to each and stays there; it names only that container), its own temp folder, the
//! system folders every AppContainer may read, and no network unless the profile allows it. It
//! cannot read the rest of the person's profile, so credential folders need no rule of their own,
//! and tools installed there (rustup, per-user Node) cannot run.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::SandboxProfile;

#[cfg(windows)]
mod native;

/// The first argument that makes a host the sandbox's helper.
pub const HELPER_ARG: &str = "__sendril-sandbox";
/// The helper's exit code when it could not sandbox the command, which then did not run.
pub const NOT_SANDBOXED: u8 = 126;

/// `path` without the `\\?\` form `canonicalize` gives on Windows, which `cmd` refuses as a
/// working folder and which compares as different from the usual form.
#[must_use]
pub fn plain_path(path: &Path) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{share}"))
    } else {
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
    }
}

/// Whether `inner` is `folder` or lies in it, as Windows compares names: without regard to case
/// or to which way the slashes lean.
#[cfg_attr(not(windows), allow(dead_code))]
fn holds(folder: &Path, inner: &Path) -> bool {
    let parts = |path: &Path| -> Vec<String> {
        plain_path(path)
            .to_string_lossy()
            .to_lowercase()
            .split(['\\', '/'])
            .filter(|part| !part.is_empty() && *part != ".")
            .map(str::to_owned)
            .collect()
    };
    parts(inner).starts_with(&parts(folder))
}

/// What the helper was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Invocation {
    /// The folders and network the command gets.
    pub(super) profile: SandboxProfile,
    /// The program to run.
    pub(super) program: OsString,
    /// Its arguments.
    pub(super) args: Vec<OsString>,
}

/// The command that runs `command` under `profile` through `helper`.
pub(super) fn helper_command(
    helper: &std::path::Path,
    profile: &SandboxProfile,
    command: &Command,
) -> Command {
    let mut wrapped = Command::new(helper);
    wrapped.arg(HELPER_ARG);
    for folder in &profile.writable {
        wrapped.arg("--write").arg(folder);
    }
    for folder in &profile.denied {
        wrapped.arg("--deny").arg(folder);
    }
    if profile.network {
        wrapped.arg("--network");
    }
    wrapped
        .arg("--")
        .arg(command.get_program())
        .args(command.get_args());
    wrapped
}

/// Reads back what [`helper_command`] wrote after [`HELPER_ARG`].
pub(super) fn parse_invocation(args: impl IntoIterator<Item = OsString>) -> Option<Invocation> {
    let mut args = args.into_iter();
    let mut profile = SandboxProfile {
        writable: Vec::new(),
        denied: Vec::new(),
        secrets_in: Vec::new(),
        network: false,
    };
    loop {
        let flag = args.next()?;
        match flag.to_str()? {
            "--write" => profile.writable.push(PathBuf::from(args.next()?)),
            "--deny" => profile.denied.push(PathBuf::from(args.next()?)),
            "--network" => profile.network = true,
            "--" => break,
            _ => return None,
        }
    }
    Some(Invocation {
        profile,
        program: args.next()?,
        args: args.collect(),
    })
}

/// When `args` (the program's own, its name first) ask for the helper, runs the command in the
/// sandbox and returns the exit code the process should end with; otherwise `None`.
pub fn run_helper(args: impl IntoIterator<Item = OsString>) -> Option<u8> {
    let mut args = args.into_iter().skip(1);
    if args.next()?.to_str()? != HELPER_ARG {
        return None;
    }
    let outcome = parse_invocation(args)
        .ok_or_else(|| "the sandbox was asked for wrongly".to_owned())
        .and_then(|invocation| run(&invocation));
    Some(match outcome {
        Ok(code) => code,
        Err(reason) => {
            eprintln!("sandbox: {reason}; the command did not run");
            NOT_SANDBOXED
        }
    })
}

#[cfg(windows)]
fn run(invocation: &Invocation) -> Result<u8, String> {
    native::run(invocation)
}

#[cfg(not(windows))]
fn run(_: &Invocation) -> Result<u8, String> {
    Err("AppContainer exists only on Windows".to_owned())
}

/// One argument as the Microsoft C runtime reads it back from a command line.
#[cfg_attr(not(windows), allow(dead_code))]
fn quoted(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '\x0b', '"']) {
        return argument.to_owned();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in argument.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                // Backslashes before a quote are doubled, and the quote escaped.
                out.extend(std::iter::repeat_n('\\', slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out.push('"');
    out
}

/// The command line of `program` with `args`. `cmd` does not read the C runtime's quoting: its
/// line after `/C` is passed whole, between one pair of quotes that `/S` takes off again.
#[cfg_attr(not(windows), allow(dead_code))]
fn command_line(program: &str, args: &[String]) -> String {
    let name = program.rsplit(['\\', '/']).next().unwrap_or(program);
    let is_cmd = name.eq_ignore_ascii_case("cmd") || name.eq_ignore_ascii_case("cmd.exe");
    if is_cmd
        && let [flag, line] = args
        && flag.eq_ignore_ascii_case("/C")
    {
        return format!("{} /D /S /C \"{line}\"", quoted(program));
    }
    let mut out = quoted(program);
    for argument in args {
        out.push(' ');
        out.push_str(&quoted(argument));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_helper_is_told_reads_back() {
        let profile = SandboxProfile {
            writable: vec!["w".into(), "t".into()],
            denied: vec!["d".into()],
            secrets_in: Vec::new(),
            network: true,
        };
        let mut shell = Command::new("cmd");
        shell.arg("/C").arg("echo \"a b\" -- --write");
        let wrapped = helper_command(std::path::Path::new("host"), &profile, &shell);
        let mut args = wrapped.get_args().map(ToOwned::to_owned);
        assert_eq!(args.next().as_deref(), Some(HELPER_ARG.as_ref()));
        assert_eq!(
            parse_invocation(args),
            Some(Invocation {
                profile,
                program: "cmd".into(),
                args: vec!["/C".into(), "echo \"a b\" -- --write".into()],
            })
        );
        assert_eq!(parse_invocation(["--write".into()]), None);
        assert_eq!(parse_invocation(["--nope".into()]), None);
        assert_eq!(run_helper(["host".into(), "run".into()]), None);
    }

    #[test]
    fn a_credential_folder_is_found_whichever_way_its_path_is_written() {
        let home = Path::new(r"\\?\C:\Users\Me");
        assert!(holds(home, Path::new(r"c:\users\me\.ssh")));
        assert!(holds(home, Path::new(r"C:/Users/Me")));
        assert!(!holds(home, Path::new(r"C:\Users\Meander\.ssh")));
        assert_eq!(plain_path(home), Path::new(r"C:\Users\Me"));
        assert_eq!(
            plain_path(Path::new(r"\\?\UNC\server\share")),
            Path::new(r"\\server\share")
        );
    }

    #[test]
    fn cmd_gets_its_line_whole_and_others_get_c_quoting() {
        assert_eq!(
            command_line("cmd", &["/C".into(), "echo \"a b\" & dir".into()]),
            "cmd /D /S /C \"echo \"a b\" & dir\""
        );
        assert_eq!(
            command_line(
                "C:\\Program Files\\x.exe",
                &["a\"b".into(), "c\\".into(), "d e\\".into(), String::new()]
            ),
            "\"C:\\Program Files\\x.exe\" \"a\\\"b\" c\\ \"d e\\\\\" \"\""
        );
    }
}
