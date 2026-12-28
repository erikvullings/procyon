//! Finding other devices with mDNS/DNS-SD. What is found is only a hint: the certificate decides
//! who a device is.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};

use mdns_sd::{ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};
use uuid::Uuid;

use crate::error::LanError;

const SERVICE: &str = "_procyon._udp.local.";

/// A device announcing itself on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredDevice {
    /// Its id.
    pub id: Uuid,
    /// The name it gives itself.
    pub name: String,
    /// Where it listens.
    pub address: SocketAddr,
}

fn failed(error: mdns_sd::Error) -> LanError {
    LanError::Connection(format!("discovery failed: {error}"))
}

/// Announces this device and keeps the list of others, until dropped.
pub struct Discovery {
    daemon: ServiceDaemon,
    found: Arc<Mutex<HashMap<String, DiscoveredDevice>>>,
}

impl Discovery {
    /// Starts announcing and looking.
    ///
    /// # Errors
    /// Multicast is not available.
    pub fn start(id: Uuid, name: &str, port: u16) -> Result<Self, LanError> {
        let daemon = ServiceDaemon::new().map_err(failed)?;
        let instance = id.simple().to_string();
        let properties = [("id", id.to_string()), ("name", name.to_owned())];
        let service = ServiceInfo::new(
            SERVICE,
            &instance,
            &format!("{instance}.local."),
            "",
            port,
            &properties[..],
        )
        .map_err(failed)?
        .enable_addr_auto();
        daemon.register(service).map_err(failed)?;
        let events = daemon.browse(SERVICE).map_err(failed)?;
        let found = Arc::new(Mutex::new(HashMap::new()));
        let list = Arc::clone(&found);
        std::thread::spawn(move || {
            while let Ok(event) = events.recv() {
                let mut list = list.lock().unwrap_or_else(PoisonError::into_inner);
                match event {
                    ServiceEvent::ServiceResolved(service) => {
                        if let Some(device) = device(&service).filter(|device| device.id != id) {
                            list.insert(service.fullname.clone(), device);
                        }
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        list.remove(&fullname);
                    }
                    _ => {}
                }
            }
        });
        Ok(Self { daemon, found })
    }

    /// The devices seen now.
    #[must_use]
    pub fn devices(&self) -> Vec<DiscoveredDevice> {
        let mut devices: Vec<_> = self
            .found
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        devices.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        devices
    }
}

fn device(service: &ResolvedService) -> Option<DiscoveredDevice> {
    let id = service.txt_properties.get_property_val_str("id")?;
    // IPv4 first: a link-local IPv6 address is of no use without its interface.
    let address = service
        .addresses
        .iter()
        .map(mdns_sd::ScopedIp::to_ip_addr)
        .filter(|address| !address.is_loopback())
        .min_by_key(|address| match address {
            IpAddr::V4(v4) => (u8::from(v4.is_link_local()), *address),
            IpAddr::V6(_) => (2, *address),
        })?;
    Some(DiscoveredDevice {
        id: Uuid::parse_str(id).ok()?,
        name: service
            .txt_properties
            .get_property_val_str("name")
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect(),
        address: SocketAddr::new(address, service.port),
    })
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}
