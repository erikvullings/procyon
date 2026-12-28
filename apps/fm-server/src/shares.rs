//! Expiring read-only links to files of this server (task 0539).
//!
//! A link's address holds 128 random bits and is the only permission it needs. Links live in
//! memory: restarting the server ends them all.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};
use fm_domain::Location;
use thiserror::Error;
use tokio::sync::Semaphore;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::auth::DeviceId;

/// Where the pages of shared links are served.
pub(crate) const PUBLIC_PREFIX: &str = "/api/v1/shared/";
/// Longest a link can live.
pub(crate) const MAX_LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Most links at once.
const MAX_LINKS: usize = 100;
/// Most items one link names.
const MAX_ITEMS: usize = 500;
/// Downloads through links at one time, all links together.
const MAX_DOWNLOADS: usize = 8;

/// Why a link was not made.
#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum ShareError {
    #[error("choose between 1 and {MAX_ITEMS} files or folders")]
    ItemCount,
    #[error("a link lasts between one second and 30 days")]
    Lifetime,
    #[error("there are too many links; revoke one first")]
    TooMany,
}

/// One shared file or folder.
#[derive(Debug, Clone)]
pub(crate) struct SharedItem {
    pub(crate) name: String,
    pub(crate) location: Location,
    pub(crate) folder: bool,
}

/// A link that is open.
#[derive(Debug)]
pub(crate) struct Link {
    pub(crate) id: Uuid,
    token: String,
    pub(crate) items: Vec<SharedItem>,
    pub(crate) expires_at: DateTime<Utc>,
    pub(crate) expires: Instant,
    /// Cancelled when the link is revoked, so that running downloads stop.
    pub(crate) revoked: CancellationToken,
    /// The paired device that made it; the link ends with that device's access.
    pub(crate) device: Option<DeviceId>,
}

impl Link {
    /// The page's path on this server.
    pub(crate) fn path(&self) -> String {
        format!("{PUBLIC_PREFIX}{}/", self.token)
    }
}

/// The links of this server.
pub(crate) struct Shares {
    links: Mutex<HashMap<String, Arc<Link>>>,
    pub(crate) downloads: Arc<Semaphore>,
}

impl Default for Shares {
    fn default() -> Self {
        Self {
            links: Mutex::default(),
            downloads: Arc::new(Semaphore::new(MAX_DOWNLOADS)),
        }
    }
}

impl Shares {
    pub(crate) fn create(
        &self,
        items: Vec<SharedItem>,
        lifetime: Duration,
        device: Option<DeviceId>,
    ) -> Result<Arc<Link>, ShareError> {
        if items.is_empty() || items.len() > MAX_ITEMS {
            return Err(ShareError::ItemCount);
        }
        if lifetime.is_zero() || lifetime > MAX_LIFETIME {
            return Err(ShareError::Lifetime);
        }
        let mut links = self.open();
        if links.len() >= MAX_LINKS {
            return Err(ShareError::TooMany);
        }
        let token: String = fm_credentials::random_bytes::<16>()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let link = Arc::new(Link {
            id: Uuid::new_v4(),
            token: token.clone(),
            items,
            expires_at: Utc::now() + lifetime,
            expires: Instant::now() + lifetime,
            revoked: CancellationToken::new(),
            device,
        });
        links.insert(token, Arc::clone(&link));
        Ok(link)
    }

    /// The open links, the one that ends first at the front.
    pub(crate) fn list(&self) -> Vec<Arc<Link>> {
        let mut links: Vec<_> = self.open().values().cloned().collect();
        links.sort_by_key(|link| link.expires);
        links
    }

    pub(crate) fn find(&self, token: &str) -> Option<Arc<Link>> {
        self.open().get(token).cloned()
    }

    /// Whether there was such a link.
    pub(crate) fn revoke(&self, id: Uuid) -> bool {
        let mut links = self.open();
        let Some(token) = links
            .values()
            .find(|link| link.id == id)
            .map(|link| link.token.clone())
        else {
            return false;
        };
        if let Some(link) = links.remove(&token) {
            link.revoked.cancel();
        }
        true
    }

    /// The links that have not expired.
    fn open(&self) -> MutexGuard<'_, HashMap<String, Arc<Link>>> {
        // Every change is a single insert or remove, so a poisoned map is still whole.
        let mut links = self.links.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        links.retain(|_, link| link.expires > now);
        links
    }
}
