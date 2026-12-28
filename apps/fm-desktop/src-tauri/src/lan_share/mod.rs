//! Quick sharing with any device on the local network (task 0539): a short-lived web page,
//! shown as a QR code, that downloads exactly the chosen files and folders.
//!
//! The page is plain HTTP, because phones refuse self-signed certificates: anyone on the
//! network who sees the address can download, and the dialog says so. The address holds 128
//! random bits, requests name shared items by number (never by path), and only addresses on
//! the local network are answered.

mod archive;
pub(crate) mod commands;
mod http;
pub(crate) mod receive;

use receive::Receiver;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tokio::net::TcpListener;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Longest a share can stay open.
pub(crate) const MAX_MINUTES: u32 = 8 * 60;
/// Most shares open at once.
const MAX_SHARES: usize = 8;
/// Most items one share names.
const MAX_ITEMS: usize = 500;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ShareError {
    #[error("{0}")]
    Invalid(String),
    #[error("this computer has no local network address")]
    NoNetwork,
    #[error("cannot share on the local network: {0}")]
    Listen(#[from] std::io::Error),
}

/// One shared file or folder.
#[derive(Debug, Clone)]
pub(super) struct Item {
    name: String,
    path: PathBuf,
    folder: bool,
}

/// What the person sees of a running share.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareInfo {
    pub(crate) id: Uuid,
    pub(crate) url: String,
    /// The address as a QR code, an SVG document.
    pub(crate) qr_svg: String,
    pub(crate) names: Vec<String>,
    /// The folder files sent back go to, when the page takes them.
    pub(crate) receive_folder: Option<String>,
    /// Unix time in milliseconds.
    pub(crate) expires_at: u64,
}

struct Running {
    info: ShareInfo,
    expires: Instant,
    stop: CancellationToken,
}

/// The shares that are open. They end with the process.
#[derive(Default)]
pub(crate) struct LanShares {
    running: Arc<Mutex<HashMap<Uuid, Running>>>,
}

impl LanShares {
    /// Shares `paths` on the local network for `lifetime`.
    pub(crate) async fn start(
        &self,
        paths: Vec<PathBuf>,
        lifetime: Duration,
        receive: Option<Receiver>,
    ) -> Result<ShareInfo, ShareError> {
        self.start_on(local_network_address()?, paths, lifetime, receive)
            .await
    }

    async fn start_on(
        &self,
        address: IpAddr,
        paths: Vec<PathBuf>,
        lifetime: Duration,
        receive: Option<Receiver>,
    ) -> Result<ShareInfo, ShareError> {
        if lifetime.is_zero() || lifetime > Duration::from_secs(u64::from(MAX_MINUTES) * 60) {
            return Err(ShareError::Invalid(format!(
                "a share can stay open for at most {MAX_MINUTES} minutes"
            )));
        }
        // A page that takes files may offer none.
        let items = if paths.is_empty() && receive.is_some() {
            Vec::new()
        } else {
            items(paths)?
        };
        if self.lock().len() >= MAX_SHARES {
            return Err(ShareError::Invalid(
                "too many shares are open; stop one first".to_owned(),
            ));
        }
        let listener = TcpListener::bind(SocketAddr::new(address, 0)).await?;
        let token = receive::secret();
        let url = format!("http://{}/s/{token}/", listener.local_addr()?);
        let id = Uuid::new_v4();
        let expires = Instant::now() + lifetime;
        let expires_at = (SystemTime::now() + lifetime)
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            });
        let info = ShareInfo {
            id,
            qr_svg: qr_svg(&url)?,
            url,
            names: items.iter().map(|item| item.name.clone()).collect(),
            receive_folder: receive.as_ref().map(Receiver::folder_name),
            expires_at,
        };
        let stop = CancellationToken::new();
        self.lock().insert(
            id,
            Running {
                info: info.clone(),
                expires,
                stop: stop.clone(),
            },
        );
        let running = Arc::clone(&self.running);
        let served = http::serve(listener, token, items, receive, stop.clone());
        tokio::spawn(async move {
            tokio::select! {
                () = served => {}
                () = tokio::time::sleep_until(expires) => stop.cancel(),
                () = stop.cancelled() => {}
            }
            locked(&running).remove(&id);
        });
        Ok(info)
    }

    /// The open shares, the one that ends first at the front.
    pub(crate) fn list(&self) -> Vec<ShareInfo> {
        let now = Instant::now();
        let mut shares: Vec<ShareInfo> = self
            .lock()
            .values()
            .filter(|share| share.expires > now && !share.stop.is_cancelled())
            .map(|share| share.info.clone())
            .collect();
        shares.sort_by_key(|share| share.expires_at);
        shares
    }

    /// Ends a share, cutting off downloads that are under way.
    pub(crate) fn stop(&self, id: Uuid) {
        if let Some(share) = self.lock().remove(&id) {
            share.stop.cancel();
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Uuid, Running>> {
        locked(&self.running)
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every change is a single insert or remove, so a poisoned map is still whole.
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn items(paths: Vec<PathBuf>) -> Result<Vec<Item>, ShareError> {
    if paths.is_empty() || paths.len() > MAX_ITEMS {
        return Err(ShareError::Invalid(format!(
            "choose between 1 and {MAX_ITEMS} files or folders"
        )));
    }
    paths
        .into_iter()
        .map(|path| {
            let kind = std::fs::symlink_metadata(&path)?.file_type();
            let name = path.file_name().and_then(|name| name.to_str());
            match name {
                Some(name) if kind.is_file() || kind.is_dir() => Ok(Item {
                    name: name.to_owned(),
                    folder: kind.is_dir(),
                    path,
                }),
                _ => Err(ShareError::Invalid(format!(
                    "{} is not a file or folder that can be shared",
                    path.display()
                ))),
            }
        })
        .collect()
}

/// The address this computer uses on its own network. Connecting a UDP socket sends nothing;
/// it only asks the system which interface it would use.
fn local_network_address() -> Result<IpAddr, ShareError> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
    let address = socket.local_addr()?.ip();
    match address {
        IpAddr::V4(v4) if v4.is_private() || v4.is_link_local() => Ok(address),
        _ => Err(ShareError::NoNetwork),
    }
}

fn qr_svg(text: &str) -> Result<String, ShareError> {
    let code = qrcode::QrCode::new(text.as_bytes())
        .map_err(|error| ShareError::Invalid(format!("cannot draw the QR code: {error}")))?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .build())
}
