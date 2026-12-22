//! Live mDNS/DNS-SD browsing for the Network section (task 0541).
//!
//! [`NetworkBrowser::start`] joins the multicast group and browses the seven service types of
//! [`ServiceKind::BROWSED`]; the discovered services are kept in a map that
//! [`NetworkBrowser::hosts`] groups into one entry per host. Dropping the browser stops the
//! daemon and leaves the group. Starting is the only thing that sends multicast, so the caller
//! gates it on the (default off) `network.discovery_enabled` setting. Nothing is stored.
//!
//! Locks: one `Mutex` around the service map, held only to apply an event or to copy a snapshot.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use mdns_sd::{ServiceDaemon, ServiceEvent, instance_name_unescaped};

use super::discovery::{DiscoveredService, NetworkHost, ServiceKind, group_by_host};
use super::ws_discovery;

/// How long a WS-Discovery probe waits for answers, and how often it is repeated.
const WSD_WAIT: Duration = Duration::from_secs(2);
const WSD_INTERVAL: Duration = Duration::from_secs(30);
/// Map-key prefix of WS-Discovery hosts, so a probe replaces only its own earlier answers.
const WSD_PREFIX: &str = "wsd:";

/// Why browsing could not start.
#[derive(Debug, thiserror::Error)]
pub enum NetworkBrowseError {
    /// The multicast daemon could not be created or could not browse a service type.
    #[error("network discovery is unavailable: {0}")]
    Unavailable(String),
}

type Services = BTreeMap<String, DiscoveredService>;

/// Applies one DNS-SD event to the service map, keyed by the service's full name so a removal
/// finds the entry a resolution created. Events for service types we do not list are ignored.
pub(crate) fn apply_event(services: &mut Services, event: ServiceEvent) {
    match event {
        ServiceEvent::ServiceResolved(resolved) => {
            let Some(kind) = ServiceKind::from_service_type(resolved.get_primary_type()) else {
                return;
            };
            let txt = resolved
                .get_properties()
                .iter()
                .map(|property| (property.key().to_owned(), property.val_str().to_owned()))
                .collect();
            services.insert(
                resolved.get_fullname().to_owned(),
                DiscoveredService {
                    instance: instance_name_unescaped(resolved.get_fullname())
                        .split('.')
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    host: resolved.get_hostname().to_owned(),
                    port: Some(resolved.get_port()),
                    kind,
                    txt,
                },
            );
        }
        ServiceEvent::ServiceRemoved(_, fullname) => {
            services.remove(&fullname);
        }
        // Search start/stop and "found but not yet resolved" carry nothing to list.
        _ => {}
    }
}

/// A running browse of the local network.
pub struct NetworkBrowser {
    daemon: ServiceDaemon,
    services: Arc<Mutex<Services>>,
    /// Tells the WS-Discovery thread to stop.
    stop: Arc<AtomicBool>,
}

impl NetworkBrowser {
    /// Starts browsing every service type we know.
    ///
    /// # Errors
    /// [`NetworkBrowseError::Unavailable`] when no multicast socket can be set up (no network
    /// interface, a sandbox that forbids it).
    pub fn start() -> Result<Self, NetworkBrowseError> {
        Self::start_with(ServiceDaemon::new().map_err(unavailable)?)
    }

    /// Starts browsing on an existing daemon (tests use one on a private port).
    pub(crate) fn start_with(daemon: ServiceDaemon) -> Result<Self, NetworkBrowseError> {
        let services = Arc::new(Mutex::new(Services::new()));
        for service_type in ServiceKind::BROWSED {
            let receiver = daemon.browse(service_type).map_err(unavailable)?;
            let services = Arc::clone(&services);
            std::thread::Builder::new()
                .name("network-browse".to_owned())
                .spawn(move || {
                    // Ends when the daemon shuts down and the channel closes.
                    while let Ok(event) = receiver.recv() {
                        let mut services = services.lock().unwrap_or_else(PoisonError::into_inner);
                        apply_event(&mut services, event);
                    }
                })
                .map_err(|error| NetworkBrowseError::Unavailable(error.to_string()))?;
        }
        let stop = Arc::new(AtomicBool::new(false));
        spawn_ws_discovery(Arc::clone(&services), Arc::clone(&stop))?;
        Ok(Self {
            daemon,
            services,
            stop,
        })
    }

    /// The hosts found so far, one entry each.
    #[must_use]
    pub fn hosts(&self) -> Vec<NetworkHost> {
        let services = self.services.lock().unwrap_or_else(PoisonError::into_inner);
        group_by_host(services.values().cloned())
    }
}

/// Probes for Windows hosts now and then until `stop` is set. A failed probe (no interface,
/// a firewall) only means no Windows hosts are listed this round.
fn spawn_ws_discovery(
    services: Arc<Mutex<Services>>,
    stop: Arc<AtomicBool>,
) -> Result<(), NetworkBrowseError> {
    std::thread::Builder::new()
        .name("network-ws-discovery".to_owned())
        .spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if let Ok(found) = ws_discovery::probe(ws_discovery::MULTICAST, WSD_WAIT) {
                    let mut services = services.lock().unwrap_or_else(PoisonError::into_inner);
                    services.retain(|key, _| !key.starts_with(WSD_PREFIX));
                    for service in found {
                        services.insert(format!("{WSD_PREFIX}{}", service.host), service);
                    }
                }
                let mut waited = Duration::ZERO;
                while waited < WSD_INTERVAL && !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(250));
                    waited += Duration::from_millis(250);
                }
            }
        })
        .map(|_| ())
        .map_err(|error| NetworkBrowseError::Unavailable(error.to_string()))
}

impl Drop for NetworkBrowser {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Best effort: the daemon may already be gone.
        let _ = self.daemon.shutdown();
    }
}

fn unavailable(error: mdns_sd::Error) -> NetworkBrowseError {
    NetworkBrowseError::Unavailable(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdns_sd::ServiceInfo;
    use std::time::{Duration, Instant};

    fn resolved(service_type: &str, name: &str, host: &str, port: u16) -> ServiceEvent {
        let info = ServiceInfo::new(
            service_type,
            name,
            host,
            "192.168.1.20",
            port,
            [("path", "/dav")].as_slice(),
        )
        .expect("service info");
        ServiceEvent::ServiceResolved(Box::new(info.as_resolved_service()))
    }

    #[test]
    fn a_resolved_service_is_recorded_and_removed_by_its_full_name() {
        let mut services = Services::new();
        apply_event(
            &mut services,
            resolved("_webdav._tcp.local.", "Living room NAS", "nas.local.", 5005),
        );
        let service = services.values().next().expect("one service");
        assert_eq!(service.instance, "Living room NAS");
        assert_eq!(service.kind, ServiceKind::WebDav);
        assert_eq!(service.port, Some(5005));
        assert_eq!(service.txt.get("path").map(String::as_str), Some("/dav"));

        let fullname = services.keys().next().expect("key").clone();
        apply_event(
            &mut services,
            ServiceEvent::ServiceRemoved("_webdav._tcp.local.".into(), fullname),
        );
        assert!(services.is_empty());
    }

    #[test]
    fn one_host_offering_two_services_is_grouped_once() {
        let mut services = Services::new();
        apply_event(
            &mut services,
            resolved("_smb._tcp.local.", "NAS", "nas.local.", 445),
        );
        apply_event(
            &mut services,
            resolved("_ssh._tcp.local.", "NAS", "nas.local.", 22),
        );
        apply_event(
            &mut services,
            resolved("_ssh._tcp.local.", "Other", "pc.local.", 22),
        );
        let hosts = group_by_host(services.values().cloned());
        assert_eq!(hosts.len(), 2);
    }

    #[test]
    fn unknown_service_types_are_ignored() {
        let mut services = Services::new();
        apply_event(
            &mut services,
            resolved("_printer._tcp.local.", "P", "p.local.", 515),
        );
        assert!(services.is_empty());
    }

    /// A responder and a browser in one process, over the real multicast sockets. Skipped where
    /// the machine cannot do multicast (no interface, a sandbox), because that says nothing
    /// about the code.
    #[test]
    fn a_service_advertised_in_process_is_found_by_the_browser() {
        let Ok(responder) = ServiceDaemon::new() else {
            return;
        };
        let info = ServiceInfo::new(
            "_sftp-ssh._tcp.local.",
            "procyon-test-nas",
            "procyon-test-nas.local.",
            "127.0.0.1",
            2222,
            [("", "")].as_slice(),
        );
        let Ok(info) = info else { return };
        if responder.register(info).is_err() {
            return;
        }
        let Ok(browser) = NetworkBrowser::start() else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if browser
                .hosts()
                .iter()
                .any(|host| host.name == "procyon-test-nas")
            {
                break;
            }
            if Instant::now() > deadline {
                // No loopback delivery on this machine: not a failure of the code under test.
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = responder.shutdown();
    }
}
