//! The `FileManagerService` capabilities for platform.

use super::*;
use crate::settings::trash_and_eject;
use fm_transport_dto::{PurgeTrashResultDto, TrashItemDto};

impl FileManagerService {
    /// Reports which capabilities are available for the current runtime and
    /// platform, so the frontend can respond to capabilities rather than
    /// detecting operating systems itself (spec §21).
    pub fn runtime_capabilities(&self) -> RuntimeCapabilitiesDto {
        let mut capabilities = runtime_capabilities_dto(self.runtime, self.platform.capabilities());
        capabilities.fresh_install = self.fresh_install;
        capabilities.credential_storage = credential_storage_dto(self.credentials.storage_kind());
        capabilities
    }

    /// Reports runtime capabilities including the active semantic component
    /// authority and executable-download policy.
    pub async fn runtime_capabilities_with_semantic_components(&self) -> RuntimeCapabilitiesDto {
        let semantic = self.semantic_component_capabilities_dto().await;
        let mut capabilities = runtime_capabilities_dto_with_semantic(
            self.runtime,
            self.platform.capabilities(),
            semantic.authority,
            semantic.runtime_executable_download,
        );
        capabilities.fresh_install = self.fresh_install;
        capabilities.credential_storage = credential_storage_dto(self.credentials.storage_kind());
        capabilities.savable_credentials =
            u32::try_from(self.credentials.savable_count().await).unwrap_or(u32::MAX);
        capabilities
    }

    /// Saves the credentials held for this session only into the persistent store that has
    /// become reachable (task 0522), and returns the capabilities afterwards.
    pub async fn save_session_credentials(
        &self,
    ) -> Result<RuntimeCapabilitiesDto, ApplicationError> {
        self.credentials
            .save_session()
            .await
            .map_err(ApplicationError::from)?;
        Ok(self.runtime_capabilities_with_semantic_components().await)
    }

    /// Returns the active platform adapter's PNG icon for one sample entry.
    /// The adapter owns extension-level caching; this service deliberately
    /// adds no second cache layer (task 0091).
    pub fn file_icon(&self, uri: &str) -> Result<Vec<u8>, ApplicationError> {
        platform_mapping::read_file_icon(&self.platform, uri)
    }

    /// Lists what is in the system trash (task 0496).
    pub async fn trash_items(&self) -> Result<Vec<TrashItemDto>, ApplicationError> {
        trash_and_eject::list(self.platform.clone()).await
    }

    /// Puts a listed trash item back where it came from, never replacing anything.
    pub async fn restore_trash_item(&self, id: &str) -> Result<(), ApplicationError> {
        trash_and_eject::restore(self.platform.clone(), id).await
    }

    /// Permanently deletes the named trash items. Ids that are not in the trash are ignored.
    pub async fn purge_trash_items(
        &self,
        ids: &[String],
    ) -> Result<PurgeTrashResultDto, ApplicationError> {
        trash_and_eject::purge(self.platform.clone(), ids).await
    }

    /// Ejects a volume that [`Self::volumes`] lists as ejectable.
    pub async fn eject_volume(&self, uri: &str) -> Result<(), ApplicationError> {
        trash_and_eject::eject(self.platform.clone(), uri).await
    }

    /// Publishes local `locations` on the operating system's clipboard as
    /// file references (task 0247). Returns `false`, leaving the system
    /// clipboard untouched, when this host has no OS file clipboard or any
    /// entry is not a local file.
    pub async fn write_os_clipboard_files(
        &self,
        locations: &[Location],
    ) -> Result<bool, ApplicationError> {
        crate::files::os_file_clipboard::write(self.runtime, &self.platform, locations).await
    }

    /// Reads the local files referenced on the operating system's clipboard,
    /// e.g. copied in Finder or Explorer (task 0247). Empty when the host has
    /// no OS file clipboard or the clipboard holds no files.
    pub async fn read_os_clipboard_files(&self) -> Result<Vec<Location>, ApplicationError> {
        crate::files::os_file_clipboard::read(self.runtime, &self.platform).await
    }

    /// Names of a planned copy/move's sources that already exist in its destination, so the
    /// confirmation can ask for a conflict policy before the job starts (task 0062).
    pub async fn transfer_conflicts(
        &self,
        request: fm_transport_dto::TransferConflictsRequestDto,
    ) -> Result<fm_transport_dto::TransferConflictsDto, ApplicationError> {
        crate::operations::transfer_conflicts::transfer_conflicts(&self.providers, request).await
    }

    /// Lists the link kinds that can be created for `target` inside the
    /// `destination` directory (task 0168). An empty list means the pair has no
    /// link semantics, e.g. a remote provider or targets on different providers.
    pub async fn link_options(
        &self,
        request: LinkOptionsRequestDto,
    ) -> Result<LinkOptionsDto, ApplicationError> {
        crate::files::link_operation::link_options(
            &self.providers,
            &self.platform,
            &request.target.into(),
            &request.destination.into(),
        )
        .await
    }

    /// Resolves a symbolic link to the entry it points at, for read-only
    /// consumers such as the F3 viewer. Non-link entries are returned as-is.
    pub async fn resolve_link_target(
        &self,
        request: fm_transport_dto::ResolveLinkTargetRequestDto,
    ) -> Result<fm_transport_dto::EntrySummaryDto, ApplicationError> {
        crate::files::link_operation::resolve_link_target(&self.providers, &request.location.into())
            .await
            .map(fm_transport_dto::EntrySummaryDto::from)
    }

    /// Reads an entry's Finder tags (task 0136). Missing capability support
    /// or a vanished entry are both reported as [`ApplicationError::NotFound`]
    /// so a lazy per-entry frontend loader can treat them as "no tags"
    /// rather than a failure.
    pub fn finder_tags(&self, uri: &str) -> Result<FinderTagsDto, ApplicationError> {
        platform_mapping::read_finder_tags(&self.platform, uri)
    }

    /// Replaces an entry's complete set of Finder tags (task 0136),
    /// returning the persisted set back (mirrors [`Self::update_settings`]'s
    /// get/put symmetry).
    pub fn set_finder_tags(
        &self,
        uri: &str,
        request: FinderTagsDto,
    ) -> Result<FinderTagsDto, ApplicationError> {
        platform_mapping::write_finder_tags(&self.platform, uri, request)
    }

    /// Reads an entry's Spotlight comment (task 0136). Same graceful
    /// missing-capability/missing-entry handling as [`Self::finder_tags`].
    pub fn spotlight_comment(&self, uri: &str) -> Result<SpotlightCommentDto, ApplicationError> {
        platform_mapping::read_spotlight_comment(&self.platform, uri)
    }

    /// Sets or clears an entry's Spotlight comment (task 0136), returning
    /// the persisted value back.
    pub fn set_spotlight_comment(
        &self,
        uri: &str,
        request: SpotlightCommentDto,
    ) -> Result<SpotlightCommentDto, ApplicationError> {
        platform_mapping::write_spotlight_comment(&self.platform, uri, request)
    }

    /// Installs the native menu bar from `spec` (task 0133), a thin
    /// passthrough to the platform adapter. `on_action` is invoked whenever
    /// the user clicks a `NativeMenuItem::Action` item, with that item's
    /// action-registry id, so the caller can dispatch it exactly like an
    /// `invoke_action` call from the keyboard.
    pub fn install_native_menu(
        &self,
        spec: &fm_domain::NativeMenuSpec,
        on_action: Arc<dyn Fn(String) + Send + Sync>,
    ) -> Result<(), ApplicationError> {
        platform_mapping::install_native_menu(&self.platform, spec, on_action)
    }
}
