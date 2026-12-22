//! The Network section's backend: starts and stops browsing with the setting, and turns what
//! was found into DTOs (task 0541).
//!
//! Locks: one `Mutex` around the running browser, held only to start, stop or read it.

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use fm_transport_dto::{
    NetworkConnectionPrefillDto, NetworkHostDto, NetworkHostsDto, NetworkServiceDto,
    NetworkServiceKindDto,
};

use super::discovery::{
    DiscoveredService, MountCommand, MountPlatform, NetworkHost, ServiceKind, connection_prefill,
    os_mount_command,
};
use super::network_browser::NetworkBrowser;

/// Owns the browser; it exists only while discovery is both allowed and switched on.
pub(crate) struct NetworkDiscoveryService {
    allowed: AtomicBool,
    browser: Mutex<Option<NetworkBrowser>>,
}

impl NetworkDiscoveryService {
    /// `allowed` is true for the desktop host; a server host is allowed only by its operator.
    pub(crate) fn new(allowed: bool) -> Self {
        Self {
            allowed: AtomicBool::new(allowed),
            browser: Mutex::new(None),
        }
    }

    pub(crate) fn allow(&self) {
        self.allowed.store(true, Ordering::SeqCst);
    }

    pub(crate) fn is_allowed(&self) -> bool {
        self.allowed.load(Ordering::SeqCst)
    }

    /// Brings the browser in line with the setting and returns what it has found.
    pub(crate) fn hosts(&self, enabled: bool) -> NetworkHostsDto {
        let allowed = self.is_allowed();
        let mut browser = self.browser.lock().unwrap_or_else(PoisonError::into_inner);
        if !(allowed && enabled) {
            *browser = None; // dropping it leaves the multicast group
            return NetworkHostsDto {
                available: allowed,
                enabled,
                hosts: Vec::new(),
            };
        }
        if browser.is_none() {
            match NetworkBrowser::start() {
                Ok(started) => *browser = Some(started),
                Err(error) => {
                    tracing::warn!(%error, "network discovery could not start");
                    return NetworkHostsDto {
                        available: false,
                        enabled,
                        hosts: Vec::new(),
                    };
                }
            }
        }
        NetworkHostsDto {
            available: true,
            enabled,
            hosts: browser
                .as_ref()
                .map(|running| running.hosts().iter().map(host_dto).collect())
                .unwrap_or_default(),
        }
    }

    /// The command that opens `host` in the OS file browser, only for a host currently listed.
    pub(crate) fn mount_command(&self, host: &str) -> Option<MountCommand> {
        let browser = self.browser.lock().unwrap_or_else(PoisonError::into_inner);
        let listed = browser.as_ref()?.hosts().iter().any(|candidate| {
            candidate.host.eq_ignore_ascii_case(host)
                && candidate
                    .services
                    .iter()
                    .any(|service| service.kind == ServiceKind::Smb)
        });
        listed.then(|| os_mount_command(current_platform()?, host))?
    }
}

fn current_platform() -> Option<MountPlatform> {
    if cfg!(target_os = "macos") {
        Some(MountPlatform::MacOs)
    } else if cfg!(windows) {
        Some(MountPlatform::Windows)
    } else if cfg!(target_os = "linux") {
        Some(MountPlatform::Linux)
    } else {
        None
    }
}

fn kind_dto(kind: ServiceKind) -> NetworkServiceKindDto {
    match kind {
        ServiceKind::Smb => NetworkServiceKindDto::Smb,
        ServiceKind::Sftp => NetworkServiceKindDto::Sftp,
        ServiceKind::Ssh => NetworkServiceKindDto::Ssh,
        ServiceKind::WebDav => NetworkServiceKindDto::WebDav,
        ServiceKind::WebDavTls => NetworkServiceKindDto::WebDavTls,
        ServiceKind::Afp => NetworkServiceKindDto::Afp,
        ServiceKind::Nfs => NetworkServiceKindDto::Nfs,
    }
}

fn service_dto(service: &DiscoveredService) -> NetworkServiceDto {
    NetworkServiceDto {
        instance: service.instance.clone(),
        kind: kind_dto(service.kind),
        port: service.port,
        txt: service.txt.clone(),
        prefill: connection_prefill(service).map(|prefill| NetworkConnectionPrefillDto {
            protocol: prefill.protocol.to_owned(),
            host: prefill.host,
            port: prefill.port,
            path: prefill.path,
            tls: prefill.tls,
        }),
    }
}

fn host_dto(host: &NetworkHost) -> NetworkHostDto {
    NetworkHostDto {
        host: host.host.clone(),
        name: host.name.clone(),
        services: host.services.iter().map(service_dto).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_browsed_until_allowed_and_enabled() {
        let service = NetworkDiscoveryService::new(false);
        let off = service.hosts(true);
        assert!(
            !off.available && off.hosts.is_empty(),
            "a server host is not allowed"
        );
        service.allow();
        let disabled = service.hosts(false);
        assert!(disabled.available && !disabled.enabled && disabled.hosts.is_empty());
        assert!(
            service.browser.lock().expect("lock").is_none(),
            "switched off: no multicast socket is open"
        );
    }

    #[test]
    fn a_smb_host_maps_to_a_mountable_dto_and_sftp_to_a_prefill() {
        let sftp = DiscoveredService {
            instance: "NAS".into(),
            host: "nas.local.".into(),
            port: Some(2222),
            kind: ServiceKind::Sftp,
            txt: Default::default(),
        };
        let dto = service_dto(&sftp);
        assert_eq!(dto.kind, NetworkServiceKindDto::Sftp);
        let prefill = dto.prefill.expect("sftp pre-fills");
        assert_eq!((prefill.host.as_str(), prefill.port), ("nas.local", 2222));
        let smb = DiscoveredService {
            kind: ServiceKind::Smb,
            ..sftp
        };
        assert!(service_dto(&smb).prefill.is_none());
    }

    #[test]
    fn an_unlisted_host_is_never_mounted() {
        let service = NetworkDiscoveryService::new(true);
        assert!(service.mount_command("anything.local").is_none());
    }
}
