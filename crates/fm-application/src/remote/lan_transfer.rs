//! Transfer between computers on the local network (task 0453): keeps who this computer is and
//! whom it is paired with, listens while enabled, and turns sending and receiving into operations.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_lan::{
    ConflictPolicy, DeviceIdentity, Discovery, Fingerprint, IncomingOffer, LanError, Node, Peers,
    Progress, Source,
};
use fm_operations::{
    CodedFailure, ConflictResolution, ExecutionError, ExecutionOutcome, Operation,
    OperationExecutor, OperationKind, OperationPlan, OperationProgressReporter, PauseToken,
    PlanItem,
};
use fm_transport_dto::{
    LanConflictPolicyDto, LanDeviceDto, LanOfferDto, LanPeerDto, LanStatusDto, LocationDto,
    OperationDto,
};
use fm_vfs::EntryRef;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::operations::operations_coordinator::OperationsCoordinator;

const FILE: &str = "lan.json";
const MAX_OFFERS: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PeerRecord {
    id: Uuid,
    name: String,
    fingerprint: Fingerprint,
    #[serde(default)]
    auto_accept_folder: Option<LocationDto>,
}

/// What is kept between runs. It holds the private key, so only the person may read it.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    enabled: bool,
    device_name: String,
    identity: Option<DeviceIdentity>,
    peers: Vec<PeerRecord>,
}

struct Book {
    path: PathBuf,
    saved: Mutex<Saved>,
}

impl Book {
    /// The name the person knows a device by, not the one it gives itself today.
    fn name_of(&self, offer: &IncomingOffer) -> String {
        self.saved()
            .peers
            .iter()
            .find(|peer| peer.fingerprint == offer.fingerprint)
            .map_or_else(|| offer.name.clone(), |peer| peer.name.clone())
    }

    fn saved(&self) -> MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self, saved: &Saved) -> std::io::Result<()> {
        use std::io::Write as _;
        let temporary = self.path.with_extension("tmp");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut file = options.open(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(saved)?)?;
        file.sync_all()?;
        std::fs::rename(temporary, &self.path)
    }

    fn change<T>(&self, change: impl FnOnce(&mut Saved) -> T) -> Result<T, ApplicationError> {
        let mut saved = self.saved();
        let result = change(&mut saved);
        self.write(&saved).map_err(|error| {
            tracing::warn!(%error, "could not save the paired devices");
            ApplicationError::Internal
        })?;
        Ok(result)
    }
}

impl Peers for Book {
    fn is_paired(&self, fingerprint: Fingerprint) -> bool {
        self.saved()
            .peers
            .iter()
            .any(|peer| peer.fingerprint == fingerprint)
    }

    fn paired(&self, id: Uuid, name: &str, fingerprint: Fingerprint) {
        let result = self.change(|saved| {
            // Pairing again replaces what was known about the device.
            saved
                .peers
                .retain(|peer| peer.id != id && peer.fingerprint != fingerprint);
            saved.peers.push(PeerRecord {
                id,
                name: name.to_owned(),
                fingerprint,
                auto_accept_folder: None,
            });
        });
        if result.is_err() {
            tracing::warn!("a pairing will be forgotten when Procyon quits");
        }
    }
}

struct Running {
    node: Node,
    discovery: Option<Discovery>,
    stop: CancellationToken,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.cancel();
        self.node.stop();
    }
}

type Offers = Arc<Mutex<HashMap<Uuid, IncomingOffer>>>;

/// Transfer between computers on the local network.
pub(crate) struct LanTransferService {
    book: Arc<Book>,
    operations: Arc<OperationsCoordinator>,
    running: Mutex<Option<Running>>,
    offers: Offers,
}

fn invalid(message: impl Into<String>) -> ApplicationError {
    ApplicationError::InvalidRequest(message.into())
}

fn failed(error: LanError) -> ApplicationError {
    match error {
        LanError::PairingRefused => invalid("the code was not accepted; ask for a new one"),
        LanError::NotPaired => ApplicationError::PermissionDenied,
        other => invalid(other.to_string()),
    }
}

fn operation_failed(error: LanError) -> ExecutionError {
    let code = match error {
        LanError::Declined => "lanDeclined",
        LanError::NotPaired => "lanNotPaired",
        LanError::Corrupt(_) => "lanCorrupt",
        LanError::Changed(_) => "lanChanged",
        _ => "lanFailed",
    };
    CodedFailure::new(code, error.to_string())
        .with_param("detail", error.to_string())
        .into()
}

fn native(location: &LocationDto) -> Result<PathBuf, ApplicationError> {
    if location.provider_id != "local" {
        return Err(invalid("only files on this computer can be used"));
    }
    Location::from(location.clone())
        .to_native_path()
        .map_err(|error| invalid(error.to_string()))
}

fn entry_at(path: &Path) -> Result<EntryRef, ApplicationError> {
    Ok(EntryRef {
        id: EntryId::new(),
        location: Location::from_native_path(path).map_err(|error| invalid(error.to_string()))?,
    })
}

fn policy_of(policy: LanConflictPolicyDto) -> ConflictPolicy {
    match policy {
        LanConflictPolicyDto::KeepBoth => ConflictPolicy::KeepBoth,
        LanConflictPolicyDto::Replace => ConflictPolicy::Replace,
        LanConflictPolicyDto::Skip => ConflictPolicy::Skip,
    }
}

fn offer_dto(id: Uuid, name: String, offer: &IncomingOffer) -> LanOfferDto {
    LanOfferDto {
        id,
        name,
        items: offer
            .manifest
            .top_names()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        files: offer
            .manifest
            .entries
            .iter()
            .filter(|entry| matches!(entry.kind, fm_lan::EntryKind::File { .. }))
            .count() as u64,
        bytes: offer.manifest.total_bytes(),
    }
}

/// What was kept, or nothing. A file that cannot be read is set aside rather than overwritten by
/// the next change: it holds this computer's key and pairings.
fn load(path: &Path) -> Saved {
    let Ok(bytes) = std::fs::read(path) else {
        return Saved::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|error| {
        tracing::warn!(%error, "the paired devices cannot be read; starting empty");
        if let Err(error) = std::fs::rename(path, path.with_extension("json.corrupt")) {
            tracing::warn!(%error, "the unreadable file could not be set aside");
        }
        Saved::default()
    })
}

impl LanTransferService {
    pub(crate) fn new(settings_folder: &Path, operations: Arc<OperationsCoordinator>) -> Self {
        let path = settings_folder.join(FILE);
        let saved = load(&path);
        Self {
            book: Arc::new(Book {
                path,
                saved: Mutex::new(saved),
            }),
            operations,
            running: Mutex::new(None),
            offers: Arc::default(),
        }
    }

    fn running(&self) -> MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn node(&self) -> Result<Node, ApplicationError> {
        self.running()
            .as_ref()
            .map(|running| running.node.clone())
            .ok_or_else(|| invalid("transfer between computers is switched off"))
    }

    fn address_of(&self, device: Uuid) -> Result<SocketAddr, ApplicationError> {
        self.running()
            .as_ref()
            .and_then(|running| running.discovery.as_ref())
            .and_then(|discovery| {
                discovery
                    .devices()
                    .into_iter()
                    .find(|found| found.id == device)
            })
            .map(|found| found.address)
            .ok_or_else(|| invalid("the device is not on the network now"))
    }

    fn peer(&self, device: Uuid) -> Result<PeerRecord, ApplicationError> {
        self.book
            .saved()
            .peers
            .iter()
            .find(|peer| peer.id == device)
            .cloned()
            .ok_or(ApplicationError::NotFound)
    }

    /// Switches listening and announcing on or off, and remembers it.
    pub(crate) fn configure(
        &self,
        enabled: bool,
        device_name: &str,
    ) -> Result<(), ApplicationError> {
        let device_name = device_name.trim();
        if device_name.is_empty() || device_name.chars().count() > 64 {
            return Err(invalid(
                "give this computer a name of at most 64 characters",
            ));
        }
        self.book.change(|saved| {
            saved.enabled = enabled;
            saved.device_name = device_name.to_owned();
        })?;
        // A new name is announced by starting again.
        self.stop();
        if enabled { self.start() } else { Ok(()) }
    }

    fn stop(&self) {
        self.running().take();
        self.offers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Starts listening if the person switched it on. Must be called inside the Tokio runtime.
    pub(crate) fn start(&self) -> Result<(), ApplicationError> {
        let mut running = self.running();
        if running.is_some() || !self.book.saved().enabled {
            return Ok(());
        }
        let identity = self.book.saved().identity.clone();
        let identity = match identity {
            Some(identity) => identity,
            None => {
                let identity = DeviceIdentity::generate().map_err(failed)?;
                self.book
                    .change(|saved| saved.identity = Some(identity.clone()))?;
                identity
            }
        };
        let name = self.book.saved().device_name.clone();
        let id = identity.id;
        let (node, mut incoming) = Node::start(
            SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            identity,
            &name,
            Arc::clone(&self.book) as Arc<dyn Peers>,
        )
        .map_err(failed)?;
        let discovery = node
            .port()
            .and_then(|port| Discovery::start(id, &name, port))
            .inspect_err(|error| tracing::warn!(%error, "other computers cannot be found"))
            .ok();
        let stop = CancellationToken::new();
        let (book, operations, offers, stopped) = (
            Arc::clone(&self.book),
            Arc::clone(&self.operations),
            Arc::clone(&self.offers),
            stop.clone(),
        );
        tokio::spawn(async move {
            loop {
                let offer = tokio::select! {
                    () = stopped.cancelled() => return,
                    offer = incoming.recv() => offer,
                };
                let Some(offer) = offer else { return };
                take(&book, &operations, &offers, offer);
            }
        });
        *running = Some(Running {
            node,
            discovery,
            stop,
        });
        Ok(())
    }

    pub(crate) fn status(&self) -> LanStatusDto {
        let found = self
            .running()
            .as_ref()
            .and_then(|running| running.discovery.as_ref().map(Discovery::devices))
            .unwrap_or_default();
        let offers = {
            let mut offers = self.offers.lock().unwrap_or_else(PoisonError::into_inner);
            offers.retain(|_, offer| offer.is_waiting());
            offers
                .iter()
                .map(|(id, offer)| offer_dto(*id, self.book.name_of(offer), offer))
                .collect()
        };
        let saved = self.book.saved();
        LanStatusDto {
            enabled: saved.enabled,
            device_name: saved.device_name.clone(),
            peers: saved
                .peers
                .iter()
                .map(|peer| LanPeerDto {
                    id: peer.id,
                    name: peer.name.clone(),
                    online: found.iter().any(|device| device.id == peer.id),
                    auto_accept_folder: peer.auto_accept_folder.clone(),
                })
                .collect(),
            devices: found
                .into_iter()
                .filter(|device| saved.peers.iter().all(|peer| peer.id != device.id))
                .map(|device| LanDeviceDto {
                    id: device.id,
                    name: device.name,
                })
                .collect(),
            offers,
        }
    }

    /// A new code to type on the other computer.
    pub(crate) fn open_pairing(&self) -> Result<String, ApplicationError> {
        Ok(self.node()?.open_pairing().digits().to_owned())
    }

    pub(crate) fn close_pairing(&self) {
        if let Ok(node) = self.node() {
            node.close_pairing();
        }
    }

    pub(crate) async fn pair(&self, device: Uuid, code: &str) -> Result<(), ApplicationError> {
        let node = self.node()?;
        let address = self.address_of(device)?;
        node.pair(address, code.trim()).await.map_err(failed)?;
        Ok(())
    }

    pub(crate) fn update_peer(
        &self,
        device: Uuid,
        name: &str,
        auto_accept_folder: Option<LocationDto>,
    ) -> Result<(), ApplicationError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(invalid("a name has 1 to 64 characters"));
        }
        if let Some(folder) = &auto_accept_folder
            && !native(folder)?.is_dir()
        {
            return Err(invalid("choose an existing folder"));
        }
        self.peer(device)?;
        self.book.change(|saved| {
            for peer in saved.peers.iter_mut().filter(|peer| peer.id == device) {
                name.clone_into(&mut peer.name);
                peer.auto_accept_folder.clone_from(&auto_accept_folder);
            }
        })
    }

    pub(crate) fn remove_peer(&self, device: Uuid) -> Result<(), ApplicationError> {
        let removed = self.peer(device).ok().map(|peer| peer.fingerprint);
        self.book
            .change(|saved| saved.peers.retain(|peer| peer.id != device))?;
        // What it already offered goes with it; dropping an offer declines it.
        self.offers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, offer| Some(offer.fingerprint) != removed);
        Ok(())
    }

    /// Sends files and folders to a paired device, as an operation. Returns the operation.
    pub(crate) async fn send(
        &self,
        device: Uuid,
        sources: &[LocationDto],
    ) -> Result<OperationDto, ApplicationError> {
        let node = self.node()?;
        let peer = self.peer(device)?;
        let address = self.address_of(device)?;
        let paths = sources.iter().map(native).collect::<Result<Vec<_>, _>>()?;
        if paths.is_empty() {
            return Err(invalid("choose something to send"));
        }
        let entries = paths
            .iter()
            .map(|path| entry_at(path))
            .collect::<Result<Vec<_>, _>>()?;
        // The same selection to the same device continues an interrupted transfer.
        let mut key = peer.fingerprint.hex();
        let mut sorted: Vec<_> = paths.iter().collect();
        sorted.sort();
        for path in sorted {
            key.push('\n');
            key.push_str(&path.to_string_lossy());
        }
        let transfer = Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes());
        let listed = paths.clone();
        let source = tokio::task::spawn_blocking(move || Source::scan(&listed))
            .await
            .map_err(|_| ApplicationError::Internal)?
            .map_err(failed)?;
        let executor = Arc::new(SendExecutor {
            node,
            address,
            fingerprint: peer.fingerprint,
            transfer,
            source,
        });
        self.operations
            .submit_prepared(OperationKind::LanSend, entries, None, executor)
    }

    fn take_offer(&self, offer: Uuid) -> Result<IncomingOffer, ApplicationError> {
        self.offers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&offer)
            .ok_or(ApplicationError::NotFound)
    }

    /// Accepts an offer into `folder`, as an operation. Returns the operation.
    pub(crate) fn accept(
        &self,
        offer: Uuid,
        folder: &LocationDto,
        policy: LanConflictPolicyDto,
    ) -> Result<OperationDto, ApplicationError> {
        let folder = native(folder)?;
        if !folder.is_dir() {
            return Err(invalid("choose an existing folder"));
        }
        let offer = self.take_offer(offer)?;
        receive(&self.operations, offer, folder, policy_of(policy))
    }

    pub(crate) async fn decline(&self, offer: Uuid) -> Result<(), ApplicationError> {
        self.take_offer(offer)?.decline().await;
        Ok(())
    }
}

/// An offer that just arrived: taken at once from a trusted device, otherwise kept to be answered.
fn take(book: &Book, operations: &OperationsCoordinator, offers: &Offers, offer: IncomingOffer) {
    let trusted = book
        .saved()
        .peers
        .iter()
        .find(|peer| peer.fingerprint == offer.fingerprint)
        .and_then(|peer| peer.auto_accept_folder.as_ref())
        .and_then(|folder| native(folder).ok())
        .filter(|folder| folder.is_dir());
    if let Some(folder) = trusted {
        if let Err(error) = receive(operations, offer, folder, ConflictPolicy::KeepBoth) {
            tracing::warn!(%error, "could not start a trusted transfer");
        }
        return;
    }
    let mut offers = offers.lock().unwrap_or_else(PoisonError::into_inner);
    offers.retain(|_, waiting| waiting.is_waiting());
    // Too many unanswered offers: the newest is dropped, which declines it.
    if offers.len() < MAX_OFFERS {
        offers.insert(Uuid::new_v4(), offer);
    }
}

fn receive(
    operations: &OperationsCoordinator,
    offer: IncomingOffer,
    folder: PathBuf,
    policy: ConflictPolicy,
) -> Result<OperationDto, ApplicationError> {
    let entries = offer
        .manifest
        .top_names()
        .into_iter()
        .map(|name| entry_at(&folder.join(name)))
        .collect::<Result<Vec<_>, _>>()?;
    let destination =
        Location::from_native_path(&folder).map_err(|error| invalid(error.to_string()))?;
    let bytes = offer.manifest.total_bytes();
    let executor = Arc::new(ReceiveExecutor {
        offer: Mutex::new(Some(offer)),
        folder,
        policy,
        bytes,
    });
    operations.submit_prepared(
        OperationKind::LanReceive,
        entries,
        Some(destination),
        executor,
    )
}

struct Forward<'a>(&'a dyn OperationProgressReporter);

impl Progress for Forward<'_> {
    fn advanced(&self, _: &str, bytes: u64) {
        self.0.report_bytes(bytes);
    }
}

/// A whole transfer is one plan item: it is one conversation with the other computer.
fn one_item(operation: &Operation, bytes: u64) -> Result<OperationPlan, ExecutionError> {
    let entry = operation
        .sources
        .first()
        .cloned()
        .ok_or_else(|| ExecutionError::Failed("nothing to transfer".into()))?;
    Ok(OperationPlan::new(vec![PlanItem::new(entry, bytes)]))
}

struct SendExecutor {
    node: Node,
    address: SocketAddr,
    fingerprint: Fingerprint,
    transfer: Uuid,
    source: Source,
}

#[async_trait]
impl OperationExecutor for SendExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        one_item(operation, self.source.manifest().total_bytes())
    }

    async fn execute(
        &self,
        _operation: &Operation,
        _item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        self.node
            .send(
                self.address,
                self.fingerprint,
                self.transfer,
                &self.source,
                &Forward(progress),
                cancellation,
            )
            .await
            .map_err(operation_failed)?;
        Ok(ExecutionOutcome::Completed)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}

struct ReceiveExecutor {
    offer: Mutex<Option<IncomingOffer>>,
    folder: PathBuf,
    policy: ConflictPolicy,
    bytes: u64,
}

#[async_trait]
impl OperationExecutor for ReceiveExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        one_item(operation, self.bytes)
    }

    async fn execute(
        &self,
        _operation: &Operation,
        _item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let offer = self
            .offer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| {
                ExecutionError::Failed("ask the sender to send again to continue".into())
            })?;
        offer
            .accept(&self.folder, self.policy, &Forward(progress), cancellation)
            .await
            .map_err(operation_failed)?;
        Ok(ExecutionOutcome::Completed)
    }

    /// What arrived stays in the staging folder, so sending again continues.
    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_file_is_set_aside_not_lost() {
        let folder = tempfile::tempdir().expect("temp dir");
        let path = folder.path().join(FILE);
        std::fs::write(&path, "not json").expect("write");

        assert!(load(&path).peers.is_empty());

        let kept = std::fs::read_to_string(path.with_extension("json.corrupt")).expect("kept");
        assert_eq!(kept, "not json");
    }
}
