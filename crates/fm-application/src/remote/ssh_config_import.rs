//! Importing hosts from the backend machine's `~/.ssh/config` (task 0505).
//!
//! The file is read where the backend runs (the desktop app's machine, or the `fm-server` host),
//! never sent from a browser. [`read_hosts`] does the reading; [`preview`] and [`plan`] are pure
//! so they are tested without files. A re-import matches saved SSH connections by name (the
//! alias) and updates their host, port, user, certificate and jump host; it leaves the
//! authentication and the stored secret alone, because a passphrase cannot be read back.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use fm_ssh::{SshConfigHost, parse_ssh_config, proxy_jump_hops};
use fm_transport_dto::{
    ConnectionConfigurationDto, ConnectionDto, ConnectionKindDto, SshConfigHostDto,
    SshConfigPreviewDto,
};
use uuid::Uuid;

/// The largest config file or `Include`d file read.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
const DEFAULT_PORT: u16 = 22;

/// Where `~/.ssh/config` lives on this machine, `None` without a home directory.
pub(crate) fn default_config_path() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join(".ssh").join("config"))
}

/// Reads and parses the config at `path` with its `Include`s; `None` when it cannot be read.
pub(crate) fn read_hosts(path: &Path) -> Option<Vec<SshConfigHost>> {
    let text = read_bounded(path)?;
    let include = |pattern: &str| include_files(pattern);
    Some(parse_ssh_config(&text, &include))
}

fn read_bounded(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_CONFIG_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// The text of every file an `Include` pattern matches: `~` is the home directory and a relative
/// pattern is relative to `~/.ssh`, as in OpenSSH.
fn include_files(pattern: &str) -> Vec<String> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let expanded = match pattern.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if Path::new(pattern).is_absolute() => PathBuf::from(pattern),
        None => home.join(".ssh").join(pattern),
    };
    let (Some(directory), Some(file_pattern)) = (
        expanded.parent(),
        expanded.file_name().and_then(|name| name.to_str()),
    ) else {
        return Vec::new();
    };
    let Ok(matcher) = globset::Glob::new(file_pattern).map(|glob| glob.compile_matcher()) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| matcher.is_match(name))
        })
        .collect();
    paths.sort();
    paths.iter().filter_map(|path| read_bounded(path)).collect()
}

/// The saved SSH connections by name, for matching aliases.
fn saved_ssh_by_name(connections: &[ConnectionDto]) -> HashMap<&str, Uuid> {
    connections
        .iter()
        .filter(|connection| connection.kind == ConnectionKindDto::Ssh)
        .map(|connection| (connection.name.as_str(), connection.id))
        .collect()
}

/// The alias of the host `host` is reached through: the nearest `ProxyJump` hop when it is a
/// host of the file or a saved connection, else `None`; the flag says a hop was named but is
/// unknown.
fn jump_alias(host: &SshConfigHost, known: &dyn Fn(&str) -> bool) -> (Option<String>, bool) {
    let Some(value) = host.proxy_jump.as_deref() else {
        return (None, false);
    };
    let Some(nearest) = proxy_jump_hops(value).pop() else {
        return (None, false);
    };
    if known(&nearest.host) {
        (Some(nearest.host), false)
    } else {
        (None, true)
    }
}

/// What importing `hosts` would do given the saved `connections`.
pub(crate) fn preview(
    source: String,
    found: bool,
    hosts: &[SshConfigHost],
    connections: &[ConnectionDto],
) -> SshConfigPreviewDto {
    let saved = saved_ssh_by_name(connections);
    let known =
        |alias: &str| hosts.iter().any(|host| host.alias == alias) || saved.contains_key(alias);
    SshConfigPreviewDto {
        source,
        found,
        hosts: hosts
            .iter()
            .map(|host| {
                let (jump, jump_unresolved) = jump_alias(host, &known);
                SshConfigHostDto {
                    alias: host.alias.clone(),
                    host: host.target_host().to_owned(),
                    port: host.port.unwrap_or(DEFAULT_PORT),
                    user: host.user.clone().unwrap_or_default(),
                    identity_file: host.identity_files.first().cloned(),
                    certificate_file: host.certificate_files.first().cloned(),
                    jump,
                    jump_unresolved,
                    existing_connection_id: saved.get(host.alias.as_str()).copied(),
                }
            })
            .collect(),
    }
}

/// One host to create or update, with its jump host as an alias until ids are known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlannedHost {
    pub(crate) host: SshConfigHostDto,
}

/// The wanted aliases that the file has (in the file's order), and those it lacks.
pub(crate) fn plan(
    preview: SshConfigPreviewDto,
    wanted: &[String],
) -> (Vec<PlannedHost>, Vec<String>) {
    let missing = wanted
        .iter()
        .filter(|alias| !preview.hosts.iter().any(|host| &host.alias == *alias))
        .cloned()
        .collect();
    let hosts = preview
        .hosts
        .into_iter()
        .filter(|host| wanted.contains(&host.alias))
        .map(|host| PlannedHost { host })
        .collect();
    (hosts, missing)
}

/// Whether `connection` is an SSH connection (a re-import never touches other kinds).
pub(crate) fn is_ssh(connection: &ConnectionDto) -> bool {
    matches!(connection.configuration, ConnectionConfigurationDto::Ssh(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(alias: &str, jump: Option<&str>) -> SshConfigHost {
        SshConfigHost {
            alias: alias.to_owned(),
            host_name: Some(format!("{alias}.example.org")),
            user: Some("deploy".to_owned()),
            port: Some(2222),
            identity_files: vec!["~/.ssh/key".to_owned()],
            proxy_jump: jump.map(str::to_owned),
            ..SshConfigHost::default()
        }
    }

    #[test]
    fn a_preview_resolves_the_nearest_jump_host_and_flags_unknown_ones() {
        let hosts = [
            host("bastion", None),
            host("inner", Some("outer,bastion")),
            host("stranger", Some("ops@unknown.example.org")),
        ];
        let preview = preview("~/.ssh/config".to_owned(), true, &hosts, &[]);
        assert_eq!(preview.hosts[1].jump.as_deref(), Some("bastion"));
        assert!(!preview.hosts[1].jump_unresolved);
        assert_eq!(preview.hosts[2].jump, None);
        assert!(preview.hosts[2].jump_unresolved);
        assert_eq!(preview.hosts[0].port, 2222);
        assert_eq!(preview.hosts[0].host, "bastion.example.org");
        assert_eq!(
            preview.hosts[0].identity_file.as_deref(),
            Some("~/.ssh/key")
        );
    }

    #[test]
    fn a_plan_keeps_the_wanted_hosts_in_file_order_and_reports_the_missing_ones() {
        let hosts = [host("a", None), host("b", None), host("c", None)];
        let preview = preview(String::new(), true, &hosts, &[]);
        let (planned, missing) = plan(
            preview,
            &["c".to_owned(), "a".to_owned(), "gone".to_owned()],
        );
        let aliases: Vec<_> = planned.iter().map(|p| p.host.alias.as_str()).collect();
        assert_eq!(aliases, ["a", "c"]);
        assert_eq!(missing, ["gone"]);
    }

    #[test]
    fn an_unreadable_file_gives_no_hosts() {
        assert!(read_hosts(Path::new("/definitely/not/here/config")).is_none());
    }
}
