//! Fixed command templates for server-side operations over SSH (task 0506).
//!
//! Every command Procyon may run on a server is a variant of [`RemoteCommand`]: a fixed template
//! whose only variable parts are paths and patterns, each passed through [`shell_quote`]. There is
//! no free-form command, so a file named `; rm -rf ~` stays a file name. Owns no state.

/// Quotes `text` as one POSIX shell word: single quotes, with each embedded single quote written
/// as `'\''`. Everything inside single quotes is literal to a POSIX shell, newlines included.
#[must_use]
pub fn shell_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for character in text.chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    quoted
}

/// Which flavour of command-line tools a server has (found once per connection with
/// [`RemoteCommand::Uname`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolFlavour {
    /// GNU coreutils (Linux): `cp -a`, `sha256sum`.
    Gnu,
    /// BSD userland (macOS, FreeBSD): `cp -Rp`, `shasum -a 256`.
    Bsd,
}

impl ToolFlavour {
    /// The flavour that goes with the output of `uname -s`; anything unknown is treated as GNU.
    #[must_use]
    pub fn from_uname(output: &str) -> Self {
        match output.trim() {
            "Darwin" | "FreeBSD" | "OpenBSD" | "NetBSD" | "DragonFly" => Self::Bsd,
            _ => Self::Gnu,
        }
    }
}

/// One command Procyon may run on a server. Paths are absolute server paths, never shell text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteCommand<'a> {
    /// `uname -s`: which tool flavour the server has.
    Uname,
    /// Copies `source` to `destination`, keeping modes and times.
    Copy {
        /// Tool flavour of the server.
        flavour: ToolFlavour,
        /// Absolute path to copy.
        source: &'a str,
        /// Absolute path of the copy.
        destination: &'a str,
    },
    /// SHA-256 of one file.
    Sha256 {
        /// Tool flavour of the server.
        flavour: ToolFlavour,
        /// Absolute path of the file.
        path: &'a str,
    },
    /// Extracts a tar archive (any compression `tar` detects) into an existing folder.
    TarExtract {
        /// Absolute path of the archive.
        archive: &'a str,
        /// Existing folder to extract into.
        destination: &'a str,
    },
    /// Extracts a zip archive into an existing folder.
    Unzip {
        /// Absolute path of the archive.
        archive: &'a str,
        /// Existing folder to extract into.
        destination: &'a str,
    },
    /// Paths below `root` whose name matches the glob `pattern` ignoring case, one per line.
    FindName {
        /// Folder to search below.
        root: &'a str,
        /// Glob matched against names.
        pattern: &'a str,
    },
    /// Files below `root` containing the fixed string `needle`, one path per line.
    GrepFiles {
        /// Folder to search below.
        root: &'a str,
        /// Fixed string to look for.
        needle: &'a str,
        /// Whether upper and lower case are the same.
        ignore_case: bool,
    },
    /// Disk usage in KiB of `root` and its folders down to `depth`.
    Du {
        /// Folder to measure.
        root: &'a str,
        /// Deepest folder level reported.
        depth: u8,
    },
}

impl RemoteCommand<'_> {
    /// The command line to send to the server's shell. Every argument is quoted, and `--` ends
    /// option parsing so a name that starts with a dash is a name, not a flag.
    #[must_use]
    pub fn command_line(&self) -> String {
        match self {
            Self::Uname => "uname -s".to_owned(),
            Self::Copy {
                flavour,
                source,
                destination,
            } => {
                let flags = match flavour {
                    ToolFlavour::Gnu => "-a",
                    ToolFlavour::Bsd => "-Rp",
                };
                format!(
                    "cp {flags} -- {} {}",
                    shell_quote(source),
                    shell_quote(destination)
                )
            }
            Self::Sha256 { flavour, path } => match flavour {
                ToolFlavour::Gnu => format!("sha256sum -- {}", shell_quote(path)),
                ToolFlavour::Bsd => format!("shasum -a 256 -- {}", shell_quote(path)),
            },
            Self::TarExtract {
                archive,
                destination,
            } => format!(
                "tar -x -f {} -C {}",
                shell_quote(archive),
                shell_quote(destination)
            ),
            Self::Unzip {
                archive,
                destination,
            } => format!(
                "unzip -q -- {} -d {}",
                shell_quote(archive),
                shell_quote(destination)
            ),
            Self::FindName { root, pattern } => format!(
                "find {} -iname {} -print",
                // `find` takes options before the path only for a path that starts with a dash;
                // `./` anchors a relative root, and an absolute one cannot be mistaken for one.
                shell_quote(&anchored(root)),
                shell_quote(pattern)
            ),
            Self::GrepFiles {
                root,
                needle,
                ignore_case,
            } => format!(
                "grep -rlF{} -e {} -- {}",
                if *ignore_case { "i" } else { "" },
                shell_quote(needle),
                shell_quote(root)
            ),
            Self::Du { root, depth } => {
                format!("du -k -d {depth} -- {}", shell_quote(root))
            }
        }
    }
}

/// A path that cannot start with a dash: a relative path gets `./` in front.
fn anchored(path: &str) -> String {
    if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("./{path}")
    }
}

/// The KiB figure on the last line of `du -k -d 0` output (`<kib>\t<path>`).
#[must_use]
pub fn parse_du_total(output: &str) -> Option<u64> {
    output
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// The hash in `sha256sum`/`shasum` output (`<64 hex digits>  <path>`), lower-case.
#[must_use]
pub fn parse_sha256(output: &str) -> Option<String> {
    let digest = output.split_whitespace().next()?;
    (digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| digest.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn du_total_is_the_first_number_of_the_last_line() {
        assert_eq!(parse_du_total("1234\t/srv/data\n"), Some(1234));
        assert_eq!(parse_du_total("du: cannot read\n"), None);
        assert_eq!(parse_du_total(""), None);
    }
    #[cfg(unix)]
    use std::process::Command;

    /// Names a hostile (or just unlucky) file could have.
    #[cfg(unix)]
    const HOSTILE: [&str; 9] = [
        "plain",
        "with space",
        "it's",
        "''",
        "a'b'c",
        "-rf",
        "line\nbreak",
        "; touch pwned #",
        "$(touch pwned) `touch pwned` \"$HOME\" \\ * ?",
    ];

    /// What a real POSIX shell reads back from the quoted word.
    #[cfg(unix)]
    fn shell_reads(text: &str) -> Vec<u8> {
        let output = Command::new("sh")
            .arg("-c")
            .arg(format!("printf %s {}", shell_quote(text)))
            .output()
            .expect("sh runs");
        output.stdout
    }

    #[cfg(unix)]
    #[test]
    fn a_quoted_name_is_read_back_exactly_by_a_real_shell() {
        for name in HOSTILE {
            assert_eq!(shell_reads(name), name.as_bytes(), "{name:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_hostile_name_in_a_command_line_runs_nothing_extra() {
        let directory = tempfile::tempdir().expect("temp dir");
        for name in HOSTILE {
            let command = RemoteCommand::Du {
                root: name,
                depth: 1,
            }
            .command_line();
            // `echo` replaces the real tool: the point is what the shell does with the words.
            let output = Command::new("sh")
                .current_dir(directory.path())
                .arg("-c")
                .arg(command.replacen("du -k -d 1 -- ", "printf '%s\\n' ", 1))
                .output()
                .expect("sh runs");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                format!("{name}\n"),
                "{name:?}"
            );
        }
        assert!(
            !directory.path().join("pwned").exists(),
            "no command in a name may run"
        );
    }

    #[test]
    fn quoting_escapes_single_quotes_and_nothing_else() {
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("a b"), "'a b'");
    }

    #[test]
    fn templates_are_fixed_and_end_option_parsing() {
        let gnu = RemoteCommand::Copy {
            flavour: ToolFlavour::Gnu,
            source: "/a/-x",
            destination: "/b",
        };
        assert_eq!(gnu.command_line(), "cp -a -- '/a/-x' '/b'");
        let bsd = RemoteCommand::Copy {
            flavour: ToolFlavour::Bsd,
            source: "/a",
            destination: "/b",
        };
        assert_eq!(bsd.command_line(), "cp -Rp -- '/a' '/b'");
        assert_eq!(
            RemoteCommand::Sha256 {
                flavour: ToolFlavour::Bsd,
                path: "/f"
            }
            .command_line(),
            "shasum -a 256 -- '/f'"
        );
        assert_eq!(
            RemoteCommand::FindName {
                root: "-rf",
                pattern: "*.txt"
            }
            .command_line(),
            "find './-rf' -iname '*.txt' -print"
        );
        assert_eq!(RemoteCommand::Uname.command_line(), "uname -s");
    }

    #[test]
    fn the_tool_flavour_follows_uname() {
        assert_eq!(ToolFlavour::from_uname("Linux\n"), ToolFlavour::Gnu);
        assert_eq!(ToolFlavour::from_uname("Darwin\n"), ToolFlavour::Bsd);
        assert_eq!(ToolFlavour::from_uname("FreeBSD"), ToolFlavour::Bsd);
        assert_eq!(ToolFlavour::from_uname("SunOS"), ToolFlavour::Gnu);
    }

    #[test]
    fn a_digest_is_read_from_sha256_output() {
        let hex = "ab".repeat(32);
        assert_eq!(
            parse_sha256(&format!("{hex}  /some file\n")),
            Some(hex.clone())
        );
        assert_eq!(
            parse_sha256(&format!("{}  x", hex.to_uppercase())),
            Some(hex)
        );
        assert_eq!(parse_sha256("sha256sum: x: No such file"), None);
        assert_eq!(parse_sha256(""), None);
    }
}
