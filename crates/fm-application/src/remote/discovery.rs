//! Servers found on the local network (task 0541): the model the Network section shows, and the
//! pure parts of finding them.
//!
//! mDNS/DNS-SD browsing delivers [`DiscoveredService`]s; Windows hosts answer a WS-Discovery
//! probe, parsed by [`parse_probe_match`]. [`group_by_host`] merges them into one entry per
//! host, [`connection_prefill`] turns a service into the fields a new connection needs, and
//! [`os_mount_command`] says how the operating system opens an SMB share until native SMB (0111)
//! exists. Nothing here touches the network or stores anything.

use std::collections::BTreeMap;

/// What a discovered service offers.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ServiceKind {
    /// `_smb._tcp`, or a Windows host found through WS-Discovery.
    Smb,
    /// `_sftp-ssh._tcp`.
    Sftp,
    /// `_ssh._tcp` (a shell; SFTP usually works on the same port).
    Ssh,
    /// `_webdav._tcp`.
    WebDav,
    /// `_webdavs._tcp`.
    WebDavTls,
    /// `_afpovertcp._tcp`.
    Afp,
    /// `_nfs._tcp`.
    Nfs,
}

impl ServiceKind {
    /// The DNS-SD service types to browse.
    pub const BROWSED: [&'static str; 7] = [
        "_smb._tcp.local.",
        "_sftp-ssh._tcp.local.",
        "_ssh._tcp.local.",
        "_webdav._tcp.local.",
        "_webdavs._tcp.local.",
        "_afpovertcp._tcp.local.",
        "_nfs._tcp.local.",
    ];

    /// Maps a DNS-SD service type such as `_smb._tcp.local.` to its kind.
    #[must_use]
    pub fn from_service_type(service_type: &str) -> Option<Self> {
        let label = service_type.split('.').next()?;
        Some(match label {
            "_smb" => Self::Smb,
            "_sftp-ssh" => Self::Sftp,
            "_ssh" => Self::Ssh,
            "_webdav" => Self::WebDav,
            "_webdavs" => Self::WebDavTls,
            "_afpovertcp" => Self::Afp,
            "_nfs" => Self::Nfs,
            _ => return None,
        })
    }
}

/// One service a host advertises.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredService {
    /// The advertised instance name ("Living room NAS").
    pub instance: String,
    /// Host name, with or without the trailing dot.
    pub host: String,
    /// Port; `None` for WS-Discovery matches, which only name the host.
    pub port: Option<u16>,
    /// What it offers.
    pub kind: ServiceKind,
    /// DNS-SD TXT records (WebDAV advertises its `path`).
    pub txt: BTreeMap<String, String>,
}

/// A host and everything it offers, listed once.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NetworkHost {
    /// Host name without a trailing dot, as first seen.
    pub host: String,
    /// Display name: the first advertised instance name.
    pub name: String,
    /// Distinct services, ordered by kind then port.
    pub services: Vec<DiscoveredService>,
}

fn host_key(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// Merges services into one entry per host (compared without case or trailing dot). The same
/// kind on the same port is kept once, whichever source reported it first.
#[must_use]
pub fn group_by_host(services: impl IntoIterator<Item = DiscoveredService>) -> Vec<NetworkHost> {
    let mut hosts: BTreeMap<String, NetworkHost> = BTreeMap::new();
    for service in services {
        let key = host_key(&service.host);
        if key.is_empty() {
            continue;
        }
        let host = hosts.entry(key).or_insert_with(|| NetworkHost {
            host: service.host.trim().trim_end_matches('.').to_owned(),
            name: service.instance.clone(),
            services: Vec::new(),
        });
        if let Some(existing) = host.services.iter_mut().find(|known| {
            known.kind == service.kind
                && (known.port == service.port || known.port.is_none() || service.port.is_none())
        }) {
            // A WS-Discovery match has no port; a later mDNS record completes it.
            if existing.port.is_none() {
                existing.port = service.port;
                existing.txt = service.txt;
            }
            continue;
        }
        host.services.push(service);
    }
    let mut result: Vec<_> = hosts.into_values().collect();
    for host in &mut result {
        host.services
            .sort_by_key(|service| (service.kind, service.port));
    }
    result.sort_by_key(|host| host.name.to_lowercase());
    result
}

/// The hosts a WS-Discovery `ProbeMatches` answer names, as SMB services without a port.
///
/// Only `XAddrs` (the transport addresses) are read, whatever namespace prefix the sender used;
/// a host is the address's host part.
#[must_use]
pub fn parse_probe_match(xml: &str) -> Vec<DiscoveredService> {
    element_texts(xml, "XAddrs")
        .iter()
        .flat_map(|addresses| addresses.split_whitespace())
        .filter_map(address_host)
        .map(|host| DiscoveredService {
            instance: host.clone(),
            host,
            port: None,
            kind: ServiceKind::Smb,
            txt: BTreeMap::new(),
        })
        .collect()
}

/// The text of every element whose local name is `local`, regardless of its namespace prefix.
fn element_texts(xml: &str, local: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else { break };
        let tag = &after[..close];
        let name = tag.split_whitespace().next().unwrap_or_default();
        let element = name.rsplit(':').next().unwrap_or_default();
        let content_start = open + 1 + close + 1;
        if element == local && !name.starts_with('/') && !tag.ends_with('/') {
            let body = &rest[content_start..];
            if let Some(end) = body.find("</") {
                found.push(body[..end].trim().to_owned());
            }
        }
        rest = &rest[content_start..];
    }
    found
}

/// `http://192.168.1.5:5357/uuid` or `http://[fe80::1]:5357/x` to the host part (IPv6 without
/// brackets).
fn address_host(address: &str) -> Option<String> {
    let rest = address.split_once("://")?.1;
    let authority = rest.split('/').next()?;
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next()?
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then(|| host.to_owned())
}

/// What a new connection needs from a discovered service.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectionPrefill {
    /// `sftp` or `webdav`.
    pub protocol: &'static str,
    /// Host to connect to.
    pub host: String,
    /// Port (22 for SFTP, 80/443 for WebDAV when the service did not say).
    pub port: u16,
    /// WebDAV path from the `path` TXT record, else `/`.
    pub path: String,
    /// Whether TLS is used (WebDAV over `_webdavs`).
    pub tls: bool,
}

/// The connection to pre-fill for a service, or `None` for kinds that mount through the OS.
#[must_use]
pub fn connection_prefill(service: &DiscoveredService) -> Option<ConnectionPrefill> {
    let host = service.host.trim().trim_end_matches('.').to_owned();
    match service.kind {
        ServiceKind::Sftp | ServiceKind::Ssh => Some(ConnectionPrefill {
            protocol: "sftp",
            host,
            port: service.port.unwrap_or(22),
            path: "/".to_owned(),
            tls: false,
        }),
        ServiceKind::WebDav | ServiceKind::WebDavTls => {
            let tls = service.kind == ServiceKind::WebDavTls;
            let path = service
                .txt
                .get("path")
                .map(|path| format!("/{}", path.trim_start_matches('/')))
                .unwrap_or_else(|| "/".to_owned());
            Some(ConnectionPrefill {
                protocol: "webdav",
                host,
                port: service.port.unwrap_or(if tls { 443 } else { 80 }),
                path,
                tls,
            })
        }
        ServiceKind::Smb | ServiceKind::Afp | ServiceKind::Nfs => None,
    }
}

/// Host operating systems that can open a network share.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MountPlatform {
    /// macOS: `open smb://host/`.
    MacOs,
    /// Windows: `explorer \\host`.
    Windows,
    /// Linux: `gio mount smb://host/`.
    Linux,
}

/// A program and its arguments, to run without a shell.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MountCommand {
    /// Executable name.
    pub program: &'static str,
    /// Arguments.
    pub args: Vec<String>,
}

/// How the OS opens the share list of an SMB host. `None` when the host is not a plain host name
/// or address (so nothing odd reaches a command line).
#[must_use]
pub fn os_mount_command(platform: MountPlatform, host: &str) -> Option<MountCommand> {
    let host = host.trim().trim_end_matches('.');
    let valid = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if !valid {
        return None;
    }
    Some(match platform {
        MountPlatform::MacOs => MountCommand {
            program: "open",
            args: vec![format!("smb://{host}/")],
        },
        MountPlatform::Windows => MountCommand {
            program: "explorer",
            args: vec![format!("\\\\{host}")],
        },
        MountPlatform::Linux => MountCommand {
            program: "gio",
            args: vec!["mount".to_owned(), format!("smb://{host}/")],
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(
        instance: &str,
        host: &str,
        port: Option<u16>,
        kind: ServiceKind,
    ) -> DiscoveredService {
        DiscoveredService {
            instance: instance.to_owned(),
            host: host.to_owned(),
            port,
            kind,
            txt: BTreeMap::new(),
        }
    }

    #[test]
    fn service_types_map_to_kinds() {
        assert_eq!(
            ServiceKind::from_service_type("_smb._tcp.local."),
            Some(ServiceKind::Smb)
        );
        assert_eq!(
            ServiceKind::from_service_type("_sftp-ssh._tcp.local."),
            Some(ServiceKind::Sftp)
        );
        assert_eq!(
            ServiceKind::from_service_type("_webdavs._tcp.local."),
            Some(ServiceKind::WebDavTls)
        );
        assert_eq!(ServiceKind::from_service_type("_printer._tcp.local."), None);
        for browsed in ServiceKind::BROWSED {
            assert!(
                ServiceKind::from_service_type(browsed).is_some(),
                "{browsed}"
            );
        }
    }

    #[test]
    fn services_group_per_host_without_case_or_trailing_dot_and_without_duplicates() {
        let hosts = group_by_host([
            service("NAS", "nas.local.", Some(445), ServiceKind::Smb),
            service("NAS ssh", "NAS.local", Some(22), ServiceKind::Ssh),
            service("NAS", "nas.local.", Some(445), ServiceKind::Smb),
            service("Laptop", "laptop.local.", Some(22), ServiceKind::Ssh),
        ]);

        assert_eq!(hosts.len(), 2);
        let nas = hosts
            .iter()
            .find(|host| host.host == "nas.local")
            .expect("nas");
        assert_eq!(nas.name, "NAS");
        assert_eq!(
            nas.services.iter().map(|s| s.kind).collect::<Vec<_>>(),
            [ServiceKind::Smb, ServiceKind::Ssh]
        );
        assert_eq!(hosts[0].name, "Laptop", "ordered by display name");
    }

    #[test]
    fn a_ws_discovery_match_is_completed_by_a_later_mdns_record() {
        let hosts = group_by_host([
            service("pc", "pc.local", None, ServiceKind::Smb),
            service("PC", "pc.local.", Some(445), ServiceKind::Smb),
        ]);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].services.len(), 1);
        assert_eq!(hosts[0].services[0].port, Some(445));
    }

    #[test]
    fn probe_matches_name_their_hosts_whatever_the_namespace_prefix() {
        let xml = r#"<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope"
  xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery">
 <soap:Body><wsd:ProbeMatches><wsd:ProbeMatch>
  <wsd:Types>wsdp:Device pub:Computer</wsd:Types>
  <wsd:XAddrs>http://192.168.1.20:5357/abc http://[fe80::1]:5357/abc</wsd:XAddrs>
 </wsd:ProbeMatch></wsd:ProbeMatches></soap:Body></soap:Envelope>"#;

        let hosts: Vec<_> = parse_probe_match(xml).into_iter().map(|s| s.host).collect();

        assert_eq!(hosts, ["192.168.1.20", "fe80::1"]);
        assert!(parse_probe_match("<nothing/>").is_empty());
    }

    #[test]
    fn sftp_and_webdav_services_prefill_a_connection_and_smb_does_not() {
        let sftp = connection_prefill(&service("n", "nas.local.", Some(2222), ServiceKind::Sftp))
            .expect("sftp prefill");
        assert_eq!(
            (sftp.protocol, sftp.host.as_str(), sftp.port),
            ("sftp", "nas.local", 2222)
        );
        let ssh =
            connection_prefill(&service("n", "nas.local", None, ServiceKind::Ssh)).expect("ssh");
        assert_eq!(ssh.port, 22);

        let mut dav = service("n", "nas.local", Some(5006), ServiceKind::WebDavTls);
        dav.txt.insert("path".to_owned(), "files/home".to_owned());
        let dav = connection_prefill(&dav).expect("webdav prefill");
        assert_eq!(
            (dav.path.as_str(), dav.tls, dav.port),
            ("/files/home", true, 5006)
        );

        assert!(
            connection_prefill(&service("n", "nas.local", Some(445), ServiceKind::Smb)).is_none()
        );
    }

    #[test]
    fn os_mount_commands_are_built_per_platform_and_refuse_odd_hosts() {
        assert_eq!(
            os_mount_command(MountPlatform::MacOs, "nas.local."),
            Some(MountCommand {
                program: "open",
                args: vec!["smb://nas.local/".to_owned()]
            })
        );
        assert_eq!(
            os_mount_command(MountPlatform::Windows, "192.168.1.5").map(|c| c.args),
            Some(vec!["\\\\192.168.1.5".to_owned()])
        );
        assert_eq!(
            os_mount_command(MountPlatform::Linux, "nas").map(|c| c.args),
            Some(vec!["mount".to_owned(), "smb://nas/".to_owned()])
        );
        assert!(os_mount_command(MountPlatform::Linux, "nas; rm -rf /").is_none());
        assert!(os_mount_command(MountPlatform::MacOs, "").is_none());
    }
}
