//! Transfer between computers on the local network (task 0453). Only the desktop host calls
//! these: a server must not listen on its machine's network for someone in a browser.

use fm_transport_dto::{LanConflictPolicyDto, LanStatusDto, LocationDto, OperationDto};
use uuid::Uuid;

use super::FileManagerService;
use crate::error::ApplicationError;

impl FileManagerService {
    /// Starts listening if the person switched transfers on. Call inside the async runtime.
    pub fn start_lan_transfer(&self) {
        if let Err(error) = self.lan.start() {
            tracing::warn!(%error, "transfer between computers could not start");
        }
    }

    /// Paired devices, devices seen and offers waiting.
    #[must_use]
    pub fn lan_status(&self) -> LanStatusDto {
        self.lan.status()
    }

    /// Switches listening on or off and names this computer.
    ///
    /// # Errors
    /// The name is empty or too long, or the network cannot be listened on.
    pub fn configure_lan(&self, enabled: bool, device_name: &str) -> Result<(), ApplicationError> {
        self.lan.configure(enabled, device_name)
    }

    /// Shows a pairing code, good for one attempt.
    ///
    /// # Errors
    /// Transfer is switched off.
    pub fn open_lan_pairing(&self) -> Result<String, ApplicationError> {
        self.lan.open_pairing()
    }

    /// Takes the pairing code back.
    pub fn close_lan_pairing(&self) {
        self.lan.close_pairing();
    }

    /// Pairs with a device using the code it shows.
    ///
    /// # Errors
    /// The device is gone or the code is wrong.
    pub async fn pair_lan_device(&self, device: Uuid, code: &str) -> Result<(), ApplicationError> {
        self.lan.pair(device, code).await
    }

    /// Renames a paired device and sets whether its offers are accepted unasked.
    ///
    /// # Errors
    /// There is no such device, or the name or folder is not usable.
    pub fn update_lan_peer(
        &self,
        device: Uuid,
        name: &str,
        auto_accept_folder: Option<LocationDto>,
    ) -> Result<(), ApplicationError> {
        self.lan.update_peer(device, name, auto_accept_folder)
    }

    /// Forgets a paired device.
    ///
    /// # Errors
    /// The change cannot be saved.
    pub fn remove_lan_peer(&self, device: Uuid) -> Result<(), ApplicationError> {
        self.lan.remove_peer(device)
    }

    /// Sends files and folders to a paired device.
    ///
    /// # Errors
    /// The device is not reachable or a source cannot be sent.
    pub async fn send_to_lan_device(
        &self,
        device: Uuid,
        sources: &[LocationDto],
    ) -> Result<OperationDto, ApplicationError> {
        self.lan.send(device, sources).await
    }

    /// Accepts a waiting offer into a folder.
    ///
    /// # Errors
    /// The offer is gone or the folder is not usable.
    pub fn accept_lan_offer(
        &self,
        offer: Uuid,
        folder: &LocationDto,
        policy: LanConflictPolicyDto,
    ) -> Result<OperationDto, ApplicationError> {
        self.lan.accept(offer, folder, policy)
    }

    /// Declines a waiting offer.
    ///
    /// # Errors
    /// The offer is gone.
    pub async fn decline_lan_offer(&self, offer: Uuid) -> Result<(), ApplicationError> {
        self.lan.decline(offer).await
    }
}
