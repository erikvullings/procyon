//! One device on the network: listens, pairs, offers and accepts.

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::{Semaphore, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::Progress;
use crate::error::LanError;
use crate::identity::{DeviceIdentity, Fingerprint};
use crate::manifest::Manifest;
use crate::pairing::{Certificates, Exchange, PairingCode, Window};
use crate::receive::{self, ConflictPolicy, Received};
use crate::send::{self, Sent, Source, cancellable};
use crate::tls::{client_config, peer_fingerprint, server_config};
use crate::wire::{
    Channel, LARGE_MESSAGE, Message, PROTOCOL_VERSION, Refusal, SMALL_MESSAGE, unexpected,
};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_CONNECTIONS: usize = 8;
const MAX_NAME_CHARS: usize = 64;

/// The devices that were paired, kept by the host.
pub trait Peers: Send + Sync {
    /// Whether the device with this certificate was paired.
    fn is_paired(&self, fingerprint: Fingerprint) -> bool;
    /// Remembers a device that just proved it knows the code.
    fn paired(&self, id: Uuid, name: &str, fingerprint: Fingerprint);
}

struct Shared {
    identity: DeviceIdentity,
    name: Mutex<String>,
    peers: Arc<dyn Peers>,
    pairing: Mutex<Window>,
    offers: mpsc::Sender<IncomingOffer>,
    /// The transfers being received: two at once would write the same partial files.
    receiving: Mutex<HashSet<(Fingerprint, Uuid)>>,
}

/// Marks a transfer as being received for as long as it lives.
struct Receiving {
    shared: Arc<Shared>,
    key: (Fingerprint, Uuid),
}

impl Receiving {
    fn claim(shared: &Arc<Shared>, key: (Fingerprint, Uuid)) -> Result<Self, LanError> {
        let mut receiving = shared
            .receiving
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !receiving.insert(key) {
            return Err(LanError::AlreadyReceiving);
        }
        Ok(Self {
            shared: Arc::clone(shared),
            key,
        })
    }
}

impl Drop for Receiving {
    fn drop(&mut self) {
        self.shared
            .receiving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.key);
    }
}

impl Shared {
    fn name(&self) -> String {
        self.name
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn window(&self) -> std::sync::MutexGuard<'_, Window> {
        self.pairing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hello(&self) -> Message {
        Message::Hello {
            version: PROTOCOL_VERSION,
            device_id: self.identity.id,
            name: self.name(),
        }
    }
}

/// A listening device.
#[derive(Clone)]
pub struct Node {
    endpoint: quinn::Endpoint,
    shared: Arc<Shared>,
    stop: CancellationToken,
}

/// A device's name as shown: printable and short.
fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect()
}

/// Whether an address belongs to this computer or its local network.
fn is_local(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(address) => {
            address.is_private() || address.is_link_local() || address.is_loopback()
        }
        IpAddr::V6(address) => {
            address.is_loopback() || address.is_unique_local() || address.is_unicast_link_local()
        }
    }
}

impl Node {
    /// Starts listening. Offers from paired devices arrive on the returned channel. Must be called
    /// inside a Tokio runtime.
    ///
    /// # Errors
    /// The address cannot be listened on.
    pub fn start(
        address: SocketAddr,
        identity: DeviceIdentity,
        name: &str,
        peers: Arc<dyn Peers>,
    ) -> Result<(Self, mpsc::Receiver<IncomingOffer>), LanError> {
        let mut endpoint = quinn::Endpoint::server(server_config(&identity)?, address)?;
        endpoint.set_default_client_config(client_config(&identity)?);
        let (offers, incoming) = mpsc::channel(4);
        let node = Self {
            endpoint,
            shared: Arc::new(Shared {
                identity,
                name: Mutex::new(clean(name)),
                peers,
                pairing: Mutex::new(Window::default()),
                offers,
                receiving: Mutex::default(),
            }),
            stop: CancellationToken::new(),
        };
        tokio::spawn(accept(
            node.endpoint.clone(),
            Arc::clone(&node.shared),
            node.stop.clone(),
        ));
        Ok((node, incoming))
    }

    /// The port listened on.
    ///
    /// # Errors
    /// The listener is gone.
    pub fn port(&self) -> Result<u16, LanError> {
        Ok(self.endpoint.local_addr()?.port())
    }

    /// This device's id.
    #[must_use]
    pub fn id(&self) -> Uuid {
        self.shared.identity.id
    }

    /// Shows a new code another device can pair with once.
    #[must_use]
    pub fn open_pairing(&self) -> PairingCode {
        self.shared.window().open()
    }

    /// Takes the code back.
    pub fn close_pairing(&self) {
        self.shared.window().close();
    }

    /// Stops listening and drops every connection.
    pub fn stop(&self) {
        self.stop.cancel();
        self.endpoint.close(0u8.into(), b"stopped");
    }

    async fn connect(&self, address: SocketAddr) -> Result<(quinn::Connection, Channel), LanError> {
        if !is_local(address.ip()) {
            return Err(LanError::Connection(
                "the address is not on the local network".into(),
            ));
        }
        let connection = self.endpoint.connect(address, "procyon.local")?.await?;
        let (send, receive) = connection.open_bi().await?;
        Ok((connection, Channel { send, receive }))
    }

    /// Pairs with the device at `address` that is showing `code`. Returns its id and name.
    ///
    /// # Errors
    /// The code is wrong or expired, or the device cannot be reached.
    pub async fn pair(&self, address: SocketAddr, code: &str) -> Result<(Uuid, String), LanError> {
        let work = async {
            let (connection, mut channel) = self.connect(address).await?;
            let certificates = Certificates {
                initiator: self.shared.identity.fingerprint(),
                responder: peer_fingerprint(&connection)?,
            };
            let (exchange, message) = Exchange::initiator(code);
            channel.write(&self.shared.hello()).await?;
            channel.write(&Message::Pair { exchange: message }).await?;
            let (id, name, message, proof) = match channel.expect(SMALL_MESSAGE).await? {
                Message::PairReply {
                    device_id,
                    name,
                    exchange,
                    proof,
                } => (device_id, clean(&name), exchange, proof),
                other => return Err(unexpected(&other)),
            };
            let key = exchange.finish(&message)?;
            key.check_responder(certificates, &proof)?;
            channel
                .write(&Message::PairProof {
                    proof: key.initiator_proof(certificates)?,
                })
                .await?;
            match channel.expect(SMALL_MESSAGE).await? {
                Message::Paired => {}
                other => return Err(unexpected(&other)),
            }
            self.shared.peers.paired(id, &name, certificates.responder);
            channel.close().await;
            Ok((id, name))
        };
        tokio::time::timeout(HANDSHAKE_TIMEOUT, work)
            .await
            .map_err(|_| LanError::Connection("no answer in time".into()))?
    }

    /// Offers `source` to a paired device and sends it once accepted. Sending the same `transfer`
    /// again continues where it stopped.
    ///
    /// # Errors
    /// The device is not the paired one, declines, or the transfer fails.
    pub async fn send(
        &self,
        address: SocketAddr,
        fingerprint: Fingerprint,
        transfer: Uuid,
        source: &Source,
        progress: &dyn Progress,
        cancellation: &CancellationToken,
    ) -> Result<Sent, LanError> {
        cancellable(cancellation, async {
            let (connection, mut channel) = self.connect(address).await?;
            if peer_fingerprint(&connection)? != fingerprint
                || !self.shared.peers.is_paired(fingerprint)
            {
                return Err(LanError::NotPaired);
            }
            channel.write(&self.shared.hello()).await?;
            let sent = send::transfer(&mut channel, transfer, source, progress).await;
            channel.close().await;
            sent
        })
        .await
    }
}

/// A paired device's offer, waiting for an answer. Dropping it declines.
pub struct IncomingOffer {
    /// The sender's device id.
    pub device: Uuid,
    /// The sender's name.
    pub name: String,
    /// The sender's certificate.
    pub fingerprint: Fingerprint,
    /// The same for every attempt at one transfer.
    pub transfer: Uuid,
    /// What is offered.
    pub manifest: Manifest,
    channel: Channel,
    connection: quinn::Connection,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for IncomingOffer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("IncomingOffer")
            .field("name", &self.name)
            .field("transfer", &self.transfer)
            .finish_non_exhaustive()
    }
}

impl IncomingOffer {
    /// Receives into `folder`, which must exist.
    ///
    /// # Errors
    /// The transfer fails; what arrived is kept for another attempt.
    pub async fn accept(
        mut self,
        folder: &Path,
        policy: ConflictPolicy,
        progress: &dyn Progress,
        cancellation: &CancellationToken,
    ) -> Result<Received, LanError> {
        let claim = Receiving::claim(&self.shared, (self.fingerprint, self.transfer));
        let _claim = match claim {
            Ok(claim) => claim,
            Err(error) => {
                self.connection.close(1u8.into(), b"busy");
                return Err(error);
            }
        };
        let result = cancellable(
            cancellation,
            receive::transfer(
                &mut self.channel,
                self.fingerprint,
                self.transfer,
                &self.manifest,
                folder,
                policy,
                progress,
            ),
        )
        .await;
        if result.is_err() {
            self.connection.close(1u8.into(), b"failed");
        }
        result
    }

    /// Whether the sender is still waiting.
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.connection.close_reason().is_none()
    }

    /// Says no.
    pub async fn decline(mut self) {
        self.channel.refuse(Refusal::Declined).await;
    }
}

async fn accept(endpoint: quinn::Endpoint, shared: Arc<Shared>, stop: CancellationToken) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let incoming = tokio::select! {
            () = stop.cancelled() => return,
            incoming = endpoint.accept() => incoming,
        };
        let Some(incoming) = incoming else { return };
        if !is_local(incoming.remote_address().ip()) {
            incoming.refuse();
            continue;
        }
        let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let shared = Arc::clone(&shared);
        tokio::spawn(async move {
            let _slot = slot;
            // What goes wrong with a stranger's connection only ends that connection.
            let _ = tokio::time::timeout(HANDSHAKE_TIMEOUT, serve(incoming, &shared)).await;
        });
    }
}

async fn serve(incoming: quinn::Incoming, shared: &Arc<Shared>) -> Result<(), LanError> {
    let connection = incoming.await?;
    let fingerprint = peer_fingerprint(&connection)?;
    let (send, receive) = connection.accept_bi().await?;
    let mut channel = Channel { send, receive };
    let (device, name) = match channel.read(SMALL_MESSAGE).await? {
        Message::Hello {
            version: PROTOCOL_VERSION,
            device_id,
            name,
        } => (device_id, clean(&name)),
        Message::Hello { .. } => {
            channel.refuse(Refusal::Version).await;
            return Ok(());
        }
        other => return Err(unexpected(&other)),
    };
    // Only a paired device may send a long message.
    let paired = shared.peers.is_paired(fingerprint);
    let limit = if paired { LARGE_MESSAGE } else { SMALL_MESSAGE };
    match channel.read(limit).await? {
        Message::Pair { exchange } => {
            let certificates = Certificates {
                initiator: fingerprint,
                responder: shared.identity.fingerprint(),
            };
            let code = shared.window().take();
            let Some(code) = code else {
                channel.refuse(Refusal::Pairing).await;
                return Ok(());
            };
            let (state, message) = Exchange::responder(code.digits());
            let key = state.finish(&exchange)?;
            channel
                .write(&Message::PairReply {
                    device_id: shared.identity.id,
                    name: shared.name(),
                    exchange: message,
                    proof: key.responder_proof(certificates)?,
                })
                .await?;
            let proof = match channel.read(SMALL_MESSAGE).await? {
                Message::PairProof { proof } => proof,
                other => return Err(unexpected(&other)),
            };
            if key.check_initiator(certificates, &proof).is_err() {
                channel.refuse(Refusal::Pairing).await;
                return Ok(());
            }
            shared.peers.paired(device, &name, fingerprint);
            channel.write(&Message::Paired).await?;
            channel.close().await;
        }
        Message::Offer { transfer, manifest } => {
            if !paired {
                channel.refuse(Refusal::NotPaired).await;
                return Ok(());
            }
            if manifest.validate().is_err() {
                channel.refuse(Refusal::Manifest).await;
                return Ok(());
            }
            let offer = IncomingOffer {
                device,
                name,
                fingerprint,
                transfer,
                manifest,
                channel,
                connection,
                shared: Arc::clone(shared),
            };
            // A full queue drops the offer, which the sender sees as a lost connection.
            let _ = shared.offers.try_send(offer);
        }
        other => return Err(unexpected(&other)),
    }
    Ok(())
}
