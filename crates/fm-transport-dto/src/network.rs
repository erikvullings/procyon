//! Servers found on the local network (task 0541).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What a discovered service offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum NetworkServiceKindDto {
    /// SMB file sharing (also a Windows host found by WS-Discovery).
    Smb,
    /// SFTP over SSH.
    Sftp,
    /// SSH shell.
    Ssh,
    /// WebDAV.
    WebDav,
    /// WebDAV over TLS.
    WebDavTls,
    /// Apple Filing Protocol.
    Afp,
    /// NFS.
    Nfs,
}

/// The connection a service pre-fills in the connection editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConnectionPrefillDto {
    /// `sftp` or `webdav`.
    pub protocol: String,
    /// Host to connect to.
    pub host: String,
    /// Port.
    pub port: u16,
    /// WebDAV base path, else `/`.
    pub path: String,
    /// Whether TLS is used.
    pub tls: bool,
}

/// One service a host advertises.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NetworkServiceDto {
    /// Advertised instance name.
    pub instance: String,
    /// What it offers.
    pub kind: NetworkServiceKindDto,
    /// Port; absent for hosts found only by WS-Discovery.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// DNS-SD TXT records.
    #[serde(default)]
    pub txt: BTreeMap<String, String>,
    /// The connection to pre-fill; absent for kinds the operating system mounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefill: Option<NetworkConnectionPrefillDto>,
}

/// A host and everything it offers, listed once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NetworkHostDto {
    /// Host name without a trailing dot.
    pub host: String,
    /// Display name.
    pub name: String,
    /// Services, ordered by kind then port.
    pub services: Vec<NetworkServiceDto>,
}

/// The Network section's content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NetworkHostsDto {
    /// Whether this host may browse the network at all (desktop, or a server started with
    /// `--enable-discovery`).
    pub available: bool,
    /// Whether the person turned discovery on.
    pub enabled: bool,
    /// Hosts found so far.
    pub hosts: Vec<NetworkHostDto>,
}

/// Opens a discovered SMB host in the operating system's file browser (mounting it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MountNetworkHostRequestDto {
    /// A host name returned by the discovery list.
    pub host: String,
}
