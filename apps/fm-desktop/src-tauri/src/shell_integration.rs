//! Opt-in, per-user hooks into the operating system (task 0540): the `procyon` command, "Open in
//! Procyon" in the system file manager, Procyon as the program that opens folders, and the
//! `procyon://` link handler. Nothing needs administrator rights except the macOS command, and
//! every one can be taken away again.
//!
//! What to do is planned as data ([`Host::plan`]), so all three platforms are tested anywhere;
//! only [`Host::apply`] touches the system.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// One thing the person can switch on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Integration {
    CommandLine,
    FolderMenu,
    #[serde(rename = "defaultFolderHandler")]
    DefaultForFolders,
    Links,
}

const ALL: [Integration; 4] = [
    Integration::CommandLine,
    Integration::FolderMenu,
    Integration::DefaultForFolders,
    Integration::Links,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IntegrationStatus {
    pub(crate) integration: Integration,
    pub(crate) installed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Os {
    Mac,
    Windows,
    Linux,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    WriteFile {
        path: PathBuf,
        contents: String,
        executable: bool,
    },
    /// Replaces `link` with a symlink to `target`.
    Symlink {
        link: PathBuf,
        target: PathBuf,
    },
    Remove {
        path: PathBuf,
    },
    Run {
        program: &'static str,
        args: Vec<String>,
    },
}

/// How to tell whether an integration is on.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Marker {
    File(PathBuf),
    /// The command succeeds.
    Command {
        program: &'static str,
        args: Vec<String>,
    },
}

#[derive(Debug, Error)]
pub(crate) enum ShellIntegrationError {
    #[error("not available on this system")]
    Unsupported,
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{program} failed: {message}")]
    Command {
        program: &'static str,
        message: String,
    },
}

/// The running installation.
#[derive(Debug, Clone)]
pub(crate) struct Host {
    pub(crate) os: Os,
    /// The program to start: the app's executable, or the AppImage on Linux.
    pub(crate) executable: PathBuf,
    pub(crate) home: PathBuf,
}

impl Host {
    pub(crate) fn current() -> Option<Self> {
        let os = if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else {
            Os::Linux
        };
        // An AppImage runs from a mount that is gone after it exits; the image itself stays.
        let executable = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok())?;
        Some(Self {
            os,
            executable,
            home: dirs::home_dir()?,
        })
    }

    pub(crate) fn statuses(&self) -> Vec<IntegrationStatus> {
        ALL.into_iter()
            .filter_map(|integration| {
                let marker = self.marker(integration)?;
                Some(IntegrationStatus {
                    integration,
                    installed: is_present(&marker),
                })
            })
            .collect()
    }

    pub(crate) fn apply(
        &self,
        integration: Integration,
        enabled: bool,
    ) -> Result<(), ShellIntegrationError> {
        let steps = self
            .plan(integration, enabled)
            .ok_or(ShellIntegrationError::Unsupported)?;
        for step in steps {
            match run(&step) {
                Err(ShellIntegrationError::Io(error))
                    if self.os == Os::Mac
                        && error.kind() == std::io::ErrorKind::PermissionDenied =>
                {
                    run(&as_administrator(&step).ok_or(error)?)?;
                }
                result => result?,
            }
        }
        Ok(())
    }

    /// The steps that switch `integration` on or off, or `None` where this platform has none.
    pub(crate) fn plan(&self, integration: Integration, enabled: bool) -> Option<Vec<Step>> {
        match self.os {
            Os::Mac => self.plan_macos(integration, enabled),
            Os::Windows => Some(self.plan_windows(integration, enabled)),
            Os::Linux => Some(self.plan_linux(integration, enabled)),
        }
    }

    fn marker(&self, integration: Integration) -> Option<Marker> {
        match self.os {
            Os::Mac => {
                (integration == Integration::CommandLine).then(|| Marker::File(self.command_path()))
            }
            Os::Windows => Some(match integration {
                Integration::CommandLine => Marker::File(self.command_path()),
                Integration::FolderMenu => registry_key(r"Directory\shell\Procyon"),
                Integration::DefaultForFolders => registry_key(r"Folder\shell\ProcyonDefault"),
                Integration::Links => registry_key("procyon"),
            }),
            Os::Linux => Some(Marker::File(match integration {
                Integration::CommandLine => self.command_path(),
                Integration::FolderMenu => self.nautilus_script(),
                Integration::DefaultForFolders => self.desktop_entry("procyon-folders"),
                Integration::Links => self.desktop_entry("procyon-links"),
            })),
        }
    }

    fn command_path(&self) -> PathBuf {
        match self.os {
            Os::Mac => PathBuf::from("/usr/local/bin/procyon"),
            // On every user's PATH and writable without rights.
            Os::Windows => self
                .home
                .join("AppData/Local/Microsoft/WindowsApps/procyon.cmd"),
            Os::Linux => self.home.join(".local/bin/procyon"),
        }
    }

    /// Finder's "Open in Procyon" service and the link scheme come with the app bundle
    /// (`Info.plist`), so only the command is left to install.
    fn plan_macos(&self, integration: Integration, enabled: bool) -> Option<Vec<Step>> {
        if integration != Integration::CommandLine {
            return None;
        }
        let link = self.command_path();
        Some(vec![if enabled {
            // `…/Contents/MacOS/Procyon` → `…/Contents/Resources/procyon`.
            let contents = self.executable.parent()?.parent()?;
            Step::Symlink {
                link,
                target: contents.join("Resources/procyon"),
            }
        } else {
            Step::Remove { path: link }
        }])
    }

    fn plan_windows(&self, integration: Integration, enabled: bool) -> Vec<Step> {
        let executable = self.executable.display().to_string();
        match integration {
            Integration::CommandLine => vec![if enabled {
                Step::WriteFile {
                    path: self.command_path(),
                    contents: format!("@start \"\" \"{executable}\" %*\r\n"),
                    executable: false,
                }
            } else {
                Step::Remove {
                    path: self.command_path(),
                }
            }],
            Integration::FolderMenu => [
                (r"Directory\shell\Procyon", "%1"),
                (r"Directory\Background\shell\Procyon", "%V"),
                (r"Drive\shell\Procyon", "%1"),
            ]
            .into_iter()
            .flat_map(|(key, argument)| {
                if enabled {
                    vec![
                        reg_add(key, None, "Open in Procyon"),
                        reg_add(key, Some("Icon"), &executable),
                        reg_add(
                            &format!(r"{key}\command"),
                            None,
                            &format!("\"{executable}\" \"{argument}\""),
                        ),
                    ]
                } else {
                    vec![reg_delete(key)]
                }
            })
            .collect(),
            Integration::DefaultForFolders => {
                let key = r"Folder\shell\ProcyonDefault";
                if enabled {
                    vec![
                        reg_add(key, None, "Open in Procyon"),
                        reg_add(
                            &format!(r"{key}\command"),
                            None,
                            &format!("\"{executable}\" \"%1\""),
                        ),
                        reg_add(r"Folder\shell", None, "ProcyonDefault"),
                    ]
                } else {
                    // Deleting the per-user default hands folders back to the system's.
                    vec![
                        Step::Run {
                            program: "reg",
                            args: strings(["delete", &class_key(r"Folder\shell"), "/ve", "/f"]),
                        },
                        reg_delete(key),
                    ]
                }
            }
            Integration::Links => {
                if enabled {
                    vec![
                        reg_add("procyon", None, "URL:Procyon"),
                        reg_add("procyon", Some("URL Protocol"), ""),
                        reg_add(
                            r"procyon\shell\open\command",
                            None,
                            &format!("\"{executable}\" \"%1\""),
                        ),
                    ]
                } else {
                    vec![reg_delete("procyon")]
                }
            }
        }
    }

    fn nautilus_script(&self) -> PathBuf {
        self.home
            .join(".local/share/nautilus/scripts/Open in Procyon")
    }

    fn dolphin_menu(&self) -> PathBuf {
        self.home
            .join(".local/share/kio/servicemenus/procyon.desktop")
    }

    fn desktop_entry(&self, name: &str) -> PathBuf {
        self.home
            .join(format!(".local/share/applications/{name}.desktop"))
    }

    fn plan_linux(&self, integration: Integration, enabled: bool) -> Vec<Step> {
        let executable = self.executable.display().to_string();
        match integration {
            Integration::CommandLine => vec![if enabled {
                Step::Symlink {
                    link: self.command_path(),
                    target: self.executable.clone(),
                }
            } else {
                Step::Remove {
                    path: self.command_path(),
                }
            }],
            Integration::FolderMenu if enabled => vec![
                Step::WriteFile {
                    path: self.nautilus_script(),
                    // Nautilus passes the selection; without one, open the folder shown.
                    contents: format!(
                        "#!/bin/sh\n[ \"$#\" -eq 0 ] && set -- .\nexec {} \"$@\"\n",
                        shell_quote(&executable)
                    ),
                    executable: true,
                },
                Step::WriteFile {
                    path: self.dolphin_menu(),
                    contents: format!(
                        "[Desktop Entry]\nType=Service\nMimeType=inode/directory;\n\
                         Actions=openInProcyon\n\n[Desktop Action openInProcyon]\n\
                         Name=Open in Procyon\nExec={} %F\n",
                        desktop_quote(&executable)
                    ),
                    // Plasma ignores service menus that are not executable.
                    executable: true,
                },
            ],
            Integration::FolderMenu => vec![
                Step::Remove {
                    path: self.nautilus_script(),
                },
                Step::Remove {
                    path: self.dolphin_menu(),
                },
            ],
            Integration::DefaultForFolders => {
                self.handler_entry("procyon-folders", "inode/directory", enabled)
            }
            Integration::Links => {
                self.handler_entry("procyon-links", "x-scheme-handler/procyon", enabled)
            }
        }
    }

    /// A hidden desktop entry made the default for `mime`. Removing the file is enough to undo it:
    /// the system then falls back to the next handler.
    fn handler_entry(&self, name: &str, mime: &str, enabled: bool) -> Vec<Step> {
        let path = self.desktop_entry(name);
        if !enabled {
            return vec![Step::Remove { path }];
        }
        vec![
            Step::WriteFile {
                path,
                contents: format!(
                    "[Desktop Entry]\nType=Application\nName=Procyon\nExec={} %U\n\
                     MimeType={mime};\nNoDisplay=true\n",
                    desktop_quote(&self.executable.display().to_string())
                ),
                executable: false,
            },
            Step::Run {
                program: "xdg-mime",
                args: strings(["default", &format!("{name}.desktop"), mime]),
            },
        ]
    }
}

fn strings<const N: usize>(values: [&str; N]) -> Vec<String> {
    values.into_iter().map(str::to_owned).collect()
}

fn class_key(key: &str) -> String {
    format!(r"HKCU\Software\Classes\{key}")
}

fn registry_key(key: &str) -> Marker {
    Marker::Command {
        program: "reg",
        args: strings(["query", &class_key(key)]),
    }
}

fn reg_add(key: &str, name: Option<&str>, value: &str) -> Step {
    let mut args = strings(["add", &class_key(key)]);
    match name {
        Some(name) => args.extend(strings(["/v", name])),
        None => args.push("/ve".to_owned()),
    }
    args.extend(strings(["/d", value, "/f"]));
    Step::Run {
        program: "reg",
        args,
    }
}

fn reg_delete(key: &str) -> Step {
    Step::Run {
        program: "reg",
        args: strings(["delete", &class_key(key), "/f"]),
    }
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Quoting of an `Exec=` argument (Desktop Entry Specification).
fn desktop_quote(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        if matches!(character, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        if character == '%' {
            quoted.push('%');
        }
        quoted.push(character);
    }
    quoted.push('"');
    quoted
}

/// The same step through the macOS authorisation prompt, for `/usr/local/bin`.
fn as_administrator(step: &Step) -> Option<Step> {
    let script = match step {
        Step::Symlink { link, target } => format!(
            "mkdir -p {} && ln -sfn {} {}",
            shell_quote(&link.parent()?.display().to_string()),
            shell_quote(&target.display().to_string()),
            shell_quote(&link.display().to_string())
        ),
        Step::Remove { path } => format!("rm -f {}", shell_quote(&path.display().to_string())),
        Step::WriteFile { .. } | Step::Run { .. } => return None,
    };
    let script = script.replace('\\', r"\\").replace('"', "\\\"");
    Some(Step::Run {
        program: "/usr/bin/osascript",
        args: vec![
            "-e".to_owned(),
            format!("do shell script \"{script}\" with administrator privileges"),
        ],
    })
}

fn is_present(marker: &Marker) -> bool {
    match marker {
        // A link whose app was moved is still "installed": switching it off removes it.
        Marker::File(path) => path.symlink_metadata().is_ok(),
        Marker::Command { program, args } => quiet(program, args)
            .output()
            .is_ok_and(|output| output.status.success()),
    }
}

fn quiet(program: &str, args: &[String]) -> Command {
    let mut command = Command::new(program);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn run(step: &Step) -> Result<(), ShellIntegrationError> {
    match step {
        Step::WriteFile {
            path,
            contents,
            executable,
        } => {
            create_parent(path)?;
            std::fs::write(path, contents)?;
            #[cfg(unix)]
            if *executable {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
            }
            #[cfg(not(unix))]
            let _ = executable;
        }
        Step::Symlink { link, target } => {
            create_parent(link)?;
            remove(link)?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, link)?;
            #[cfg(not(unix))]
            let _ = target;
        }
        Step::Remove { path } => remove(path)?,
        Step::Run { program, args } => {
            let output = quiet(program, args).output()?;
            // `reg delete` of something that is already gone is what was asked for.
            let gone = args.first().is_some_and(|verb| verb == "delete");
            if !output.status.success() && !gone {
                return Err(ShellIntegrationError::Command {
                    program,
                    message: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
                });
            }
        }
    }
    Ok(())
}

fn create_parent(path: &Path) -> std::io::Result<()> {
    match path.parent() {
        Some(parent) => std::fs::create_dir_all(parent),
        None => Ok(()),
    }
}

fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(os: Os, executable: &str, home: &Path) -> Host {
        Host {
            os,
            executable: PathBuf::from(executable),
            home: home.to_path_buf(),
        }
    }

    /// Only the symlink tests ask, and those need Unix.
    #[cfg(unix)]
    fn installed(host: &Host) -> Vec<(Integration, bool)> {
        host.statuses()
            .into_iter()
            .map(|status| (status.integration, status.installed))
            .collect()
    }

    #[test]
    fn macos_offers_only_the_command_and_links_it_to_the_bundled_launcher() {
        let host = host(
            Os::Mac,
            "/Applications/Procyon.app/Contents/MacOS/Procyon",
            Path::new("/home/p"),
        );

        assert_eq!(
            host.plan(Integration::CommandLine, true),
            Some(vec![Step::Symlink {
                link: PathBuf::from("/usr/local/bin/procyon"),
                target: PathBuf::from("/Applications/Procyon.app/Contents/Resources/procyon"),
            }])
        );
        assert_eq!(host.plan(Integration::FolderMenu, true), None);
        assert_eq!(host.plan(Integration::DefaultForFolders, true), None);
    }

    #[test]
    fn windows_registers_per_user_and_quotes_the_program() {
        let host = host(
            Os::Windows,
            r"C:\Program Files\Procyon\Procyon.exe",
            Path::new("h"),
        );

        let steps = host.plan(Integration::FolderMenu, true).expect("supported");

        assert!(steps.contains(&reg_add(
            r"Directory\Background\shell\Procyon\command",
            None,
            "\"C:\\Program Files\\Procyon\\Procyon.exe\" \"%V\"",
        )));
        assert!(steps.iter().all(|step| matches!(
            step,
            Step::Run { args, .. } if args[1].starts_with(r"HKCU\")
        )));
    }

    #[cfg(unix)]
    #[test]
    fn linux_menus_and_command_install_and_come_away_again() {
        use std::os::unix::fs::PermissionsExt;

        let home = tempfile::tempdir().expect("home");
        let host = host(Os::Linux, "/opt/My Apps/procyon", home.path());

        host.apply(Integration::FolderMenu, true).expect("menu");
        host.apply(Integration::CommandLine, true).expect("command");

        let script = std::fs::read_to_string(host.nautilus_script()).expect("script");
        assert!(script.contains("exec '/opt/My Apps/procyon' \"$@\""));
        let mode = std::fs::metadata(host.dolphin_menu())
            .expect("menu file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
        assert_eq!(
            installed(&host),
            vec![
                (Integration::CommandLine, true),
                (Integration::FolderMenu, true),
                (Integration::DefaultForFolders, false),
                (Integration::Links, false),
            ]
        );

        host.apply(Integration::FolderMenu, false)
            .expect("menu off");
        host.apply(Integration::CommandLine, false)
            .expect("command off");
        host.apply(Integration::CommandLine, false).expect("again");
        assert!(installed(&host).iter().all(|(_, on)| !on));
    }

    #[test]
    fn linux_takes_over_folders_only_through_its_own_desktop_entry() {
        let host = host(Os::Linux, "/usr/bin/Procyon", Path::new("/home/p"));

        let steps = host
            .plan(Integration::DefaultForFolders, true)
            .expect("supported");

        assert!(steps.contains(&Step::Run {
            program: "xdg-mime",
            args: strings(["default", "procyon-folders.desktop", "inode/directory"]),
        }));
        assert_eq!(
            host.plan(Integration::DefaultForFolders, false),
            Some(vec![Step::Remove {
                path: PathBuf::from("/home/p/.local/share/applications/procyon-folders.desktop"),
            }])
        );
    }

    #[test]
    fn a_path_cannot_break_out_of_the_administrator_script() {
        let step = Step::Symlink {
            link: PathBuf::from("/usr/local/bin/procyon"),
            target: PathBuf::from("/tmp/a'\"; rm -rf ~"),
        };

        let Some(Step::Run { args, .. }) = as_administrator(&step) else {
            panic!("a symlink can be elevated");
        };

        assert_eq!(
            args[1],
            "do shell script \"mkdir -p '/usr/local/bin' && ln -sfn '/tmp/a'\\\\''\\\"; rm -rf ~' \
             '/usr/local/bin/procyon'\" with administrator privileges"
        );
    }
}
