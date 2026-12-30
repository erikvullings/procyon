//! [`OneDriveFileSystemProvider`]: the `FileSystemProvider` implementation
//! (task 0110).
//!
//! ## Capability choices
//!
//! `LIST`, `READ`, `WRITE`, `CREATE_DIRECTORY`, `RENAME`, `MOVE`, `WATCH` and
//! `RANDOM_ACCESS` (ranged downloads, see [`Self::read_range`]) are
//! implemented for real. `TRASH` is advertised, but **not** `DELETE`:
//! Microsoft Graph's `DELETE` always moves an item to the recycle bin for
//! both personal and business accounts - there is no API for a genuinely
//! permanent single-item delete - so [`Self::remove`] honestly refuses a
//! caller that explicitly asked for one (`RemoveOptions.use_trash == false`)
//! rather than silently downgrading to a softer guarantee than requested
//! (task 0110: "advertise TRASH honestly and never imply permanent delete
//! if unavailable"). `SERVER_SIDE_COPY` is advertised for copies inside one
//! connection (task 0507): Graph's `POST /items/{id}/copy` runs in the
//! cloud and answers with a monitor URL, polled here once a second without
//! credentials until it reports `completed`. A copy Graph refuses or fails
//! falls back to the shared streaming path (open_read + a temporary, then
//! [`Self::commit_copy`]).
//! `SET_TIMESTAMPS` is a `PATCH` of `fileSystemInfo` (task 0494, whole seconds).
//! `SET_PERMISSIONS` and `CHECKSUM` are left unset -
//! nothing in this task's acceptance criteria needs them, and advertising a
//! capability this provider has not actually exercised would be a worse
//! failure mode than honestly under-advertising (the same reasoning
//! `fm-vfs-sftp` documents for its own analogous gaps).

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::{EntryId, EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    ChangeTracking, CopyCommitOptions, CopyControl, DirectoryPage, EntryRef, EntryRevision,
    FileSystemProvider, ItemDescriptionSupport, ListOptions, PhotoFacet, PreviewRequest,
    ProviderCapabilities, ProviderChangeStream, ProviderPreview, ProviderReadStream,
    ProviderWriteStream, RemoveOptions, TransferCapabilities, TransferEndpoint, VfsError,
    WriteOptions,
};
use reqwest::header::AUTHORIZATION;
use tokio_util::io::StreamReader;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::graph::{
    ChildrenPage, DriveItem, GraphConfig, ONEDRIVE_PROVIDER, Parsed, RetryClass,
    bearer_header_value, build_url, entry_id_for, invalid_location, map_join_error, map_status,
    same_origin_family, send_with_retry, sleep_cancellably, to_entry_summary,
};
use crate::resolver::OneDriveConnectionResolver;
use crate::{delta, upload};

/// Microsoft Graph (`/me/drive`) `FileSystemProvider` (task 0110).
pub struct OneDriveFileSystemProvider {
    pub(crate) resolver: Arc<dyn OneDriveConnectionResolver>,
    pub(crate) http: reqwest::Client,
    pub(crate) config: GraphConfig,
}

impl OneDriveFileSystemProvider {
    /// Creates a provider against the production Microsoft Graph endpoint
    /// ([`GraphConfig::default`]).
    #[must_use]
    pub fn new(resolver: Arc<dyn OneDriveConnectionResolver>) -> Self {
        Self::with_config(resolver, GraphConfig::default())
    }

    /// Creates a provider with an explicit [`GraphConfig`] - the seam tests
    /// and fixtures use to point at an in-process loopback endpoint with
    /// short retry/poll timings instead of the real Microsoft Graph.
    #[must_use]
    pub fn with_config(resolver: Arc<dyn OneDriveConnectionResolver>, config: GraphConfig) -> Self {
        Self {
            resolver,
            // Redirects are never followed automatically. Every request
            // this provider issues to a preauthenticated transfer URL
            // (download/upload) is built and sent by this crate itself once
            // `@microsoft.graph.downloadUrl`/`uploadUrl` has been resolved
            // from an authenticated Graph response - never by trusting an
            // implicit redirect-following policy to correctly strip the
            // `Authorization` header on a cross-host hop (task 0110's
            // explicit bearer-exfiltration concern).
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("a minimal reqwest client configuration always builds"),
            config,
        }
    }

    pub(crate) async fn token_for(
        &self,
        connection_id: &str,
    ) -> Result<crate::resolver::OneDriveAccessToken, VfsError> {
        self.resolver.resolve(connection_id).await
    }

    /// [`Self::get_json`] for the sibling modules.
    pub(crate) async fn get_json_at<T: serde::de::DeserializeOwned>(
        &self,
        url: Url,
        connection_id: &str,
        location_text: &str,
        cancellation: &CancellationToken,
    ) -> Result<T, VfsError> {
        self.get_json(url, connection_id, location_text, cancellation)
            .await
    }

    /// Fetches and JSON-decodes one authenticated Graph resource.
    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        url: Url,
        connection_id: &str,
        location_text: &str,
        cancellation: &CancellationToken,
    ) -> Result<T, VfsError> {
        let token = self.token_for(connection_id).await?;
        let response = send_with_retry(
            || {
                self.http
                    .get(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
            },
            RetryClass::Idempotent,
            &self.config.retry,
            cancellation,
        )
        .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(map_status(status, location_text));
        }
        response.json::<T>().await.map_err(|_| VfsError::Io {
            message: "Microsoft Graph returned a response this provider could not parse".to_owned(),
        })
    }

    /// Resolves one item's metadata directly from its path address, used by
    /// both [`Self::inspect`] and [`Self::rename`] (to learn a real Graph
    /// item id - task 0110: mutation APIs that require one resolve it fresh
    /// rather than ever caching it in a [`Location`] or [`EntryId`]).
    /// Parses `location` and points it at the drive its connection is rooted at (task 0507).
    pub(crate) async fn parse(&self, location: &Location) -> Result<Parsed, VfsError> {
        Parsed::resolve(location, self.resolver.as_ref()).await
    }

    pub(crate) async fn fetch_item(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<DriveItem, VfsError> {
        let parsed = self.parse(location).await?;
        let url = build_url(&self.config, &parsed.metadata_relative_path())?;
        self.get_json(url, &parsed.connection_id, &location.uri, cancellation)
            .await
    }
}

#[async_trait]
impl FileSystemProvider for OneDriveFileSystemProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(ONEDRIVE_PROVIDER)
    }

    fn schemes(&self) -> &'static [&'static str] {
        &["onedrive"]
    }

    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        fm_vfs::validate_connection_location(location, ONEDRIVE_PROVIDER, self.schemes(), true)?;
        crate::graph::Parsed::parse(location).map(|_| ())
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::LIST
            | ProviderCapabilities::READ
            | ProviderCapabilities::WRITE
            | ProviderCapabilities::CREATE_DIRECTORY
            | ProviderCapabilities::RENAME
            | ProviderCapabilities::MOVE
            | ProviderCapabilities::TRASH
            | ProviderCapabilities::WATCH
            | ProviderCapabilities::RANDOM_ACCESS
            | ProviderCapabilities::NATIVE_PREVIEW
            | ProviderCapabilities::SET_TIMESTAMPS
    }

    /// Task 0108. The endpoint identifies the concrete connection - two
    /// different saved OneDrive connections must never compare equal, so a
    /// same-backend fast path is never chosen across them (task 0110:
    /// "multiple connection IDs remain distinct").
    ///
    /// `sized_upload`/`resumable_download` are `true` because both are
    /// genuinely implemented ([`Self::open_write_sized`]'s upload session;
    /// [`Self::read_range`]'s ranged download). `server_side_copy` is
    /// `true` for copies inside one connection (see this module's doc
    /// comment); `server_side_move` is
    /// `true` (a real same-drive `PATCH` rename/move, see [`Self::rename`]).
    /// `random_write` stays `false` - nothing in this slice implements an
    /// offset-write.
    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        let parsed = Parsed::parse(location)?;
        Ok(TransferCapabilities {
            endpoint: TransferEndpoint::new(format!(
                "{ONEDRIVE_PROVIDER}:{}",
                parsed.connection_id
            )),
            server_side_copy: true,
            server_side_move: true,
            sized_upload: true,
            resumable_download: true,
            random_read: true,
            random_write: false,
            tuning: fm_vfs::StreamTuning::ONEDRIVE,
        })
    }

    /// Microsoft Graph has no OS-level watch mechanism; change tracking is
    /// backed by its delta API instead (task 0109/0110).
    fn change_tracking(&self) -> ChangeTracking {
        ChangeTracking::DeltaApi
    }

    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        cancelled(&cancellation)?;
        if options.page_size == 0 {
            return Err(invalid_location(location));
        }
        let parsed = self.parse(location).await?;

        let url = if let Some(continuation) = &options.continuation_token {
            // Task 0110: an opaque continuation token is always called
            // verbatim, never reconstructed - and never trusted with the
            // bearer token unless it demonstrably still targets the
            // configured Graph endpoint.
            if !same_origin_family(continuation, &self.config.base_url) {
                return Err(VfsError::Io {
                    message: "Microsoft Graph continuation link failed a same-origin safety check"
                        .to_owned(),
                });
            }
            Url::parse(continuation).map_err(|_| VfsError::Io {
                message: "invalid Microsoft Graph continuation link".to_owned(),
            })?
        } else {
            build_url(
                &self.config,
                &format!(
                    "{}?$top={}",
                    parsed.children_relative_path(),
                    options.page_size
                ),
            )?
        };

        let page: ChildrenPage = self
            .get_json(url, &parsed.connection_id, &location.uri, &cancellation)
            .await?;
        cancelled(&cancellation)?;

        let mut entries = Vec::with_capacity(page.value.len());
        for item in page.value {
            let Some(name) = item.name.clone() else {
                continue;
            };
            if item.deleted.is_some() {
                continue;
            }
            let child_location = location
                .join(&name)
                .map_err(|error| map_join_error(error, location))?;
            entries.push(to_entry_summary(child_location, name, &item));
        }
        let has_more = page.next_link.is_some();
        Ok(DirectoryPage {
            entries,
            total_known_entries: None,
            has_more,
            continuation_token: page.next_link,
        })
    }

    /// `id:cTag` of every child (task 0425): the cTag changes when an item's content does, and
    /// the id survives renames, so the pair is the change key of a synced photo library.
    async fn search_names(
        &self,
        location: &Location,
        query: &str,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<Option<DirectoryPage>, VfsError> {
        cancelled(&cancellation)?;
        if options.page_size == 0 || query.is_empty() {
            return Err(invalid_location(location));
        }
        let parsed = self.parse(location).await?;
        let url = if let Some(continuation) = &options.continuation_token {
            if !same_origin_family(continuation, &self.config.base_url) {
                return Err(VfsError::Io {
                    message: "Microsoft Graph continuation link failed a same-origin safety check"
                        .to_owned(),
                });
            }
            Url::parse(continuation).map_err(|_| VfsError::Io {
                message: "invalid Microsoft Graph continuation link".to_owned(),
            })?
        } else {
            build_url(
                &self.config,
                &format!(
                    "{}?$top={}",
                    parsed.search_relative_path(query),
                    options.page_size
                ),
            )?
        };
        let page: ChildrenPage = self
            .get_json(url, &parsed.connection_id, &location.uri, &cancellation)
            .await?;
        cancelled(&cancellation)?;

        let drive_root = Location::parse(&format!("onedrive://{}/", parsed.connection_id))
            .map_err(|_| invalid_location(location))?;
        let mut entries = Vec::with_capacity(page.value.len());
        for item in page.value {
            let Some(name) = item.name.clone() else {
                continue;
            };
            // An item with no folder path cannot be given a location.
            let Some(folder_path) = item
                .parent_reference
                .as_ref()
                .and_then(|parent| parent.path.as_deref())
                .and_then(|path| path.split_once("root:"))
                .map(|(_, rest)| rest)
            else {
                continue;
            };
            if item.deleted.is_some() {
                continue;
            }
            let mut item_location = drive_root.clone();
            for segment in folder_path
                .split('/')
                .filter(|segment| !segment.is_empty())
                .chain(std::iter::once(name.as_str()))
            {
                item_location = item_location
                    .join(segment)
                    .map_err(|error| map_join_error(error, location))?;
            }
            entries.push(to_entry_summary(item_location, name, &item));
        }
        let has_more = page.next_link.is_some();
        Ok(Some(DirectoryPage {
            entries,
            total_known_entries: None,
            has_more,
            continuation_token: page.next_link,
        }))
    }

    async fn list_revisions(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<Vec<EntryRevision>>, VfsError> {
        let parsed = self.parse(location).await?;
        let mut url = build_url(
            &self.config,
            &format!(
                "{}?$select=id,name,cTag,lastModifiedDateTime,size&$top=200",
                parsed.children_relative_path()
            ),
        )?;
        let mut revisions = Vec::new();
        loop {
            cancelled(&cancellation)?;
            let page: ChildrenPage = self
                .get_json(url, &parsed.connection_id, &location.uri, &cancellation)
                .await?;
            for item in page.value {
                let Some(name) = item.name else { continue };
                if item.deleted.is_some() {
                    continue;
                }
                let revision = match item.c_tag {
                    Some(c_tag) => format!("{}:{c_tag}", item.id),
                    None => format!(
                        "{}:{}",
                        item.id,
                        item.last_modified_date_time.unwrap_or_default()
                    ),
                };
                revisions.push(EntryRevision { name, revision });
            }
            let Some(next) = page.next_link else { break };
            if !same_origin_family(&next, &self.config.base_url) {
                return Err(VfsError::Io {
                    message: "Microsoft Graph continuation link failed a same-origin safety check"
                        .to_owned(),
                });
            }
            url = Url::parse(&next).map_err(|_| VfsError::Io {
                message: "invalid Microsoft Graph continuation link".to_owned(),
            })?;
        }
        Ok(Some(revisions))
    }

    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        cancelled(&cancellation)?;
        Ok(EntryMetadata {
            entry_id: entry.id,
            permissions: None,
            ownership: None,
            extended_attributes: BTreeMap::new(),
            checksums: BTreeMap::new(),
            image_dimensions: None,
            media: None,
            archive: None,
            plugin_fields: BTreeMap::new(),
        })
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        cancelled(&cancellation)?;
        let parsed = self.parse(&entry.location).await?;
        let item = self.fetch_item(&entry.location, &cancellation).await?;
        let name = if parsed.is_root() {
            String::new()
        } else {
            entry
                .location
                .name()
                .map_err(|error| map_join_error(error, &entry.location))?
        };
        Ok(to_entry_summary(entry.location.clone(), name, &item))
    }

    async fn identity(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::FileIdentity, VfsError> {
        cancelled(&cancellation)?;
        let item = self.fetch_item(&entry.location, &cancellation).await?;
        let summary = to_entry_summary(entry.location.clone(), String::new(), &item);
        Ok(fm_vfs::FileIdentity::new(&summary, item.c_tag))
    }

    async fn folder_size(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<u64>, VfsError> {
        cancelled(&cancellation)?;
        // Graph sums a folder's size itself, so a disk-usage scan reads one item instead of
        // listing the whole tree (task 0516).
        let item = self.fetch_item(location, &cancellation).await?;
        Ok(item.folder.is_some().then_some(item.size).flatten())
    }

    async fn photo_facet(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<Option<PhotoFacet>, VfsError> {
        cancelled(&cancellation)?;
        let item = self.fetch_item(&entry.location, &cancellation).await?;
        let camera = item.photo.as_ref().and_then(|photo| {
            let parts: Vec<&str> = [photo.camera_make.as_deref(), photo.camera_model.as_deref()]
                .into_iter()
                .flatten()
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join(" "))
        });
        let facet = PhotoFacet {
            taken_at: item
                .photo
                .as_ref()
                .and_then(|photo| photo.taken_date_time.clone()),
            camera,
            latitude: item.location.as_ref().and_then(|geo| geo.latitude),
            longitude: item.location.as_ref().and_then(|geo| geo.longitude),
        };
        Ok((!facet.is_empty()).then_some(facet))
    }

    /// Graph documents `description` as writable on OneDrive Personal only; a work or school
    /// drive (`driveType` other than `personal`) refuses it, so the drive is asked first.
    async fn item_description_support(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<ItemDescriptionSupport, VfsError> {
        cancelled(&cancellation)?;
        let parsed = self.parse(location).await?;
        let url = build_url(&self.config, &parsed.drive)?;
        let drive: crate::graph::DriveInfo = self
            .get_json(url, &parsed.connection_id, &location.uri, &cancellation)
            .await?;
        Ok(match drive.drive_type.as_deref() {
            Some("personal") => ItemDescriptionSupport::Supported,
            _ => ItemDescriptionSupport::NotForThisAccount,
        })
    }

    async fn set_item_description(
        &self,
        entry: &EntryRef,
        description: &str,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        if self
            .item_description_support(&entry.location, cancellation.clone())
            .await?
            != ItemDescriptionSupport::Supported
        {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::WRITE,
            });
        }
        let parsed = self.parse(&entry.location).await?;
        let item = self.fetch_item(&entry.location, &cancellation).await?;
        if item
            .description
            .as_deref()
            .is_some_and(|existing| !existing.trim().is_empty())
        {
            return Ok(false);
        }
        let token = self.token_for(&parsed.connection_id).await?;
        let url = build_url(&self.config, &parsed.item_path(&item.id))?;
        let body = serde_json::json!({ "description": description });
        // The body states the desired end value, so resending it is safe.
        let response = send_with_retry(
            || {
                self.http
                    .patch(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
                    .json(&body)
            },
            RetryClass::Idempotent,
            &self.config.retry,
            &cancellation,
        )
        .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(map_status(status, &entry.location.uri));
        }
        Ok(true)
    }

    async fn create_share_link(
        &self,
        item: &Location,
        request: &fm_vfs::ShareLinkRequest,
        cancellation: CancellationToken,
    ) -> Result<Option<String>, VfsError> {
        cancelled(&cancellation)?;
        self.share_link(item, request, &cancellation)
            .await
            .map(Some)
    }

    async fn list_versions(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<Vec<fm_vfs::FileVersion>>, VfsError> {
        cancelled(&cancellation)?;
        self.versions_of(file, &cancellation).await.map(Some)
    }

    async fn open_version(
        &self,
        file: &Location,
        version_id: &str,
        cancellation: CancellationToken,
    ) -> Result<Option<ProviderReadStream>, VfsError> {
        cancelled(&cancellation)?;
        self.open_version_stream(file, version_id, &cancellation)
            .await
            .map(Some)
    }

    async fn restore_version(
        &self,
        file: &Location,
        version_id: &str,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        cancelled(&cancellation)?;
        self.restore(file, version_id, &cancellation).await?;
        Ok(true)
    }

    fn native_hash_algorithms(&self) -> &'static [fm_vfs::HashAlgorithm] {
        &[
            fm_vfs::HashAlgorithm::QuickXor,
            fm_vfs::HashAlgorithm::Sha1,
            fm_vfs::HashAlgorithm::Sha256,
        ]
    }

    /// The hash OneDrive computed for the content: `quickXorHash` (every account), else SHA-256 or
    /// SHA-1 where the account has them. The hash appears a moment after an upload, so an item
    /// without one yet answers `None` and the copy is read back (task 0495).
    async fn native_hash(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::NativeHash>, VfsError> {
        cancelled(&cancellation)?;
        let item = self.fetch_item(file, &cancellation).await?;
        Ok(item
            .file
            .and_then(|facet| facet.hashes)
            .and_then(|hashes| crate::graph::native_hash_of(&hashes)))
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        let summary = self.inspect(entry, cancellation).await?;
        summary.size.ok_or_else(|| VfsError::IsADirectory {
            location: entry.location.uri.clone(),
        })
    }

    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&cancellation)?;
        let parsed = self.parse(location).await?;
        let child_location = location
            .join(name)
            .map_err(|error| map_join_error(error, location))?;
        let token = self.token_for(&parsed.connection_id).await?;
        let url = build_url(&self.config, &parsed.children_relative_path())?;
        let body = serde_json::json!({
            "name": name,
            "folder": {},
            "@microsoft.graph.conflictBehavior": "fail",
        });
        let response = send_with_retry(
            || {
                self.http
                    .post(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
                    .json(&body)
            },
            // A `POST .../children` is not resent after a bare transport
            // failure: it creates a new resource rather than replacing
            // existing state, so whether a prior attempt secretly
            // succeeded is unknown. `conflictBehavior: "fail"` at least
            // ensures a genuine retry attempt reports `AlreadyExists`
            // rather than silently creating a duplicate, but that is a
            // safety net for the 429/503 case (which *is* retried - the
            // server explicitly said the request was not processed), not a
            // reason to also retry a bare transport failure.
            RetryClass::NonIdempotent,
            &self.config.retry,
            &cancellation,
        )
        .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(map_status(status, &child_location.uri));
        }
        Ok(EntryRef {
            id: entry_id_for(&child_location),
            location: child_location,
        })
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&cancellation)?;
        let from = self.parse(&source.location).await?;
        let to = self.parse(destination).await?;
        if from.connection_id != to.connection_id {
            return Err(invalid_location(destination));
        }
        let token = self.token_for(&from.connection_id).await?;

        // Resolve the source's real Graph item id: mutation APIs need it,
        // but it is never cached in the `Location`/`EntryId` (task 0110).
        let source_item = self.fetch_item(&source.location, &cancellation).await?;

        // Resolve the destination *parent's* real Graph item id (task
        // 0110: "rename/move via PATCH using destination parent real ID").
        let destination_parent = destination
            .parent()
            .map_err(|error| map_join_error(error, destination))?
            .ok_or_else(|| invalid_location(destination))?;
        let destination_parent_item = self.fetch_item(&destination_parent, &cancellation).await?;
        let new_name = destination
            .name()
            .map_err(|error| map_join_error(error, destination))?;

        let url = build_url(&self.config, &from.item_path(&source_item.id))?;
        let body = serde_json::json!({
            "name": new_name,
            "parentReference": { "id": destination_parent_item.id },
        });
        let response = send_with_retry(
            // The PATCH body states the fully desired end state (absolute
            // name and parent, not a relative delta), so resending it after
            // a bare transport failure converges to the same result either
            // way - safe to treat as idempotent.
            || {
                self.http
                    .patch(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
                    .json(&body)
            },
            RetryClass::Idempotent,
            &self.config.retry,
            &cancellation,
        )
        .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(map_status(status, &destination.uri));
        }
        Ok(EntryRef {
            id: entry_id_for(destination),
            location: destination.clone(),
        })
    }

    /// Sets `fileSystemInfo.lastModifiedDateTime`, the date OneDrive shows for the content
    /// (task 0494). Whole seconds.
    async fn set_modified_time(
        &self,
        entry: &EntryRef,
        modified_unix_seconds: i64,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        cancelled(&cancellation)?;
        let parsed = self.parse(&entry.location).await?;
        let token = self.token_for(&parsed.connection_id).await?;
        let item = self.fetch_item(&entry.location, &cancellation).await?;
        let time = chrono::DateTime::from_timestamp(modified_unix_seconds, 0)
            .ok_or_else(|| invalid_location(&entry.location))?;
        let url = build_url(&self.config, &parsed.item_path(&item.id))?;
        let body = serde_json::json!({
            "fileSystemInfo": { "lastModifiedDateTime": time.to_rfc3339_opts(chrono::SecondsFormat::Secs, true) },
        });
        // The body states the end state, so resending it is safe.
        let response = send_with_retry(
            || {
                self.http
                    .patch(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
                    .json(&body)
            },
            RetryClass::Idempotent,
            &self.config.retry,
            &cancellation,
        )
        .await?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(map_status(status, &entry.location.uri))
        }
    }

    async fn rename_exclusive(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        self.rename(source, destination, cancellation).await
    }

    /// Microsoft Graph's `DELETE` recycles a folder's entire subtree in one
    /// call - there is no separate recursive flag to honour, unlike a plain
    /// filesystem.
    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        cancelled(&cancellation)?;
        if !options.use_trash {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::DELETE,
            });
        }
        let parsed = self.parse(&entry.location).await?;
        let token = self.token_for(&parsed.connection_id).await?;
        let item = match self.fetch_item(&entry.location, &cancellation).await {
            Ok(item) => item,
            Err(VfsError::NotFound { .. }) => return Ok(()),
            Err(other) => return Err(other),
        };
        let url = build_url(&self.config, &parsed.item_path(&item.id))?;
        let response = send_with_retry(
            || {
                self.http
                    .delete(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
            },
            RetryClass::Idempotent,
            &self.config.retry,
            &cancellation,
        )
        .await?;
        let status = response.status();
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(map_status(status, &entry.location.uri))
        }
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.read_range(entry, 0, None, cancellation).await
    }

    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        cancelled(&cancellation)?;
        let parsed = self.parse(&entry.location).await?;
        if parsed.is_root() {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        }
        // One authenticated request resolves the preauthenticated download
        // URL; the transfer itself is a second, wholly separate,
        // **unauthenticated** request (task 0110: never forward the bearer
        // to a preauthenticated URL).
        let item = self.fetch_item(&entry.location, &cancellation).await?;
        let Some(download_url) = item.download_url else {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        };

        let range_header = match length {
            Some(length) if length > 0 => Some(format!("bytes={offset}-{}", offset + length - 1)),
            Some(_) => Some(format!("bytes={offset}-{offset}")),
            None if offset > 0 => Some(format!("bytes={offset}-")),
            None => None,
        };

        let http = self.http.clone();
        let response = send_with_retry(
            move || {
                let mut request = http.get(&download_url);
                if let Some(range) = &range_header {
                    request = request.header(reqwest::header::RANGE, range.clone());
                }
                request
            },
            RetryClass::Idempotent,
            &self.config.retry,
            &cancellation,
        )
        .await?;
        let status = response.status();
        if status != reqwest::StatusCode::OK && status != reqwest::StatusCode::PARTIAL_CONTENT {
            return Err(map_status(status, &entry.location.uri));
        }
        use futures::TryStreamExt;
        let stream = response.bytes_stream().map_err(std::io::Error::other);
        Ok(Box::pin(StreamReader::new(stream)))
    }

    /// A Microsoft Graph thumbnail of the requested size (task 0424): the original is never
    /// downloaded. `Ok(None)` when Graph has no thumbnail for the item.
    async fn read_preview(
        &self,
        entry: &EntryRef,
        request: PreviewRequest,
        cancellation: CancellationToken,
    ) -> Result<Option<ProviderPreview>, VfsError> {
        cancelled(&cancellation)?;
        let parsed = self.parse(&entry.location).await?;
        let token = self.token_for(&parsed.connection_id).await?;
        crate::preview::read_preview(
            &self.http,
            &self.config,
            &token,
            &parsed,
            &entry.location,
            request,
            &cancellation,
        )
        .await
    }

    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        cancelled(&cancellation)?;
        self.reject_existing_unless_overwrite(destination, options, &cancellation)
            .await?;
        Ok(upload::open_write(
            self.http.clone(),
            self.config.clone(),
            Arc::clone(&self.resolver),
            destination.clone(),
            cancellation,
        ))
    }

    async fn open_write_sized(
        &self,
        destination: &Location,
        options: WriteOptions,
        expected_size: u64,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        cancelled(&cancellation)?;
        self.reject_existing_unless_overwrite(destination, options, &cancellation)
            .await?;
        Ok(upload::open_write_sized(
            self.http.clone(),
            self.config.clone(),
            Arc::clone(&self.resolver),
            destination.clone(),
            expected_size,
            cancellation,
        ))
    }

    /// Copies inside one OneDrive through Graph's asynchronous `copy` (task 0507): the item is
    /// copied in the cloud under the temporary's name and folder, then the monitor is polled.
    /// `Ok(false)` (the streaming fallback) when Graph refuses or fails the copy.
    async fn server_side_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        self.server_side_copy_controlled(source, temporary, cancellation, Arc::default())
            .await
    }

    /// A cloud copy cannot be paused; its monitor's percentage is reported as bytes.
    async fn server_side_copy_controlled(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
        control: Arc<CopyControl>,
    ) -> Result<bool, VfsError> {
        cancelled(&cancellation)?;
        let from = self.parse(&source.location).await?;
        let to = self.parse(temporary).await?;
        if from.connection_id != to.connection_id {
            return Ok(false);
        }
        let token = self.token_for(&from.connection_id).await?;
        let source_item = self.fetch_item(&source.location, &cancellation).await?;
        let parent = temporary
            .parent()
            .map_err(|error| map_join_error(error, temporary))?
            .ok_or_else(|| invalid_location(temporary))?;
        let parent_item = self.fetch_item(&parent, &cancellation).await?;
        let name = temporary
            .name()
            .map_err(|error| map_join_error(error, temporary))?;
        let url = build_url(
            &self.config,
            &format!("{}/copy", from.item_path(&source_item.id)),
        )?;
        let body = serde_json::json!({
            "name": name,
            "parentReference": { "id": parent_item.id },
        });
        let response = send_with_retry(
            // A copy creates an item: never resent after a bare transport failure.
            || {
                self.http
                    .post(url.clone())
                    .header(AUTHORIZATION, bearer_header_value(&token))
                    .json(&body)
            },
            RetryClass::NonIdempotent,
            &self.config.retry,
            &cancellation,
        )
        .await?;
        if response.status() != reqwest::StatusCode::ACCEPTED {
            return Ok(false);
        }
        let Some(monitor) = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| Url::parse(value).ok())
            .filter(|url| matches!(url.scheme(), "http" | "https"))
        else {
            return Ok(false);
        };
        let size = source_item.size.unwrap_or(0);
        if self
            .wait_for_copy(&monitor, size, &control, &cancellation)
            .await?
        {
            return Ok(true);
        }
        // Whatever a failed copy left behind must not block the streaming fallback.
        let _ = self
            .remove(
                &entry_ref(temporary.clone()),
                RemoveOptions {
                    recursive: true,
                    use_trash: true,
                },
                cancellation,
            )
            .await;
        Ok(false)
    }

    async fn commit_copy(
        &self,
        _source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&cancellation)?;
        if self
            .inspect(&entry_ref(destination.clone()), cancellation.clone())
            .await
            .is_ok()
        {
            if !options.overwrite {
                return Err(VfsError::AlreadyExists {
                    location: destination.uri.clone(),
                });
            }
            // Graph's rename/move `PATCH` is not guaranteed to silently
            // replace an existing item sharing the destination's name (this
            // slice implements no conditional/atomic overwrite-via-rename
            // primitive), so the existing destination is recycled first.
            // This narrows, but does not remove, the window between
            // "destination gone" and "temporary renamed into place" - a
            // documented limitation shared with every provider in this
            // workspace lacking a true atomic replace primitive.
            self.remove(
                &entry_ref(destination.clone()),
                RemoveOptions {
                    recursive: true,
                    use_trash: true,
                },
                cancellation.clone(),
            )
            .await?;
        }
        self.rename(&entry_ref(temporary.clone()), destination, cancellation)
            .await
    }

    /// Discarding a temporary that was never created must succeed: the
    /// operation engine calls this on every cancellation and failure path,
    /// matching every other provider in this workspace.
    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        match self
            .remove(
                &entry_ref(temporary.clone()),
                RemoveOptions {
                    recursive: true,
                    use_trash: true,
                },
                cancellation,
            )
            .await
        {
            Ok(()) | Err(VfsError::NotFound { .. }) => Ok(()),
            Err(other) => Err(other),
        }
    }

    async fn same_filesystem(
        &self,
        source: &EntryRef,
        destination_directory: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        cancelled(&cancellation)?;
        let from = self.parse(&source.location).await?;
        let to = self.parse(destination_directory).await?;
        Ok(from.connection_id == to.connection_id)
    }

    async fn changes_since(
        &self,
        location: &Location,
        token: Option<&str>,
        cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::ChangeBatch>, VfsError> {
        self.item_changes_since(location, token, &cancellation)
            .await
            .map(Some)
    }

    async fn watch(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        delta::watch(
            self.http.clone(),
            self.config.clone(),
            Arc::clone(&self.resolver),
            location.clone(),
            cancellation,
        )
    }
}

/// How often a copy's monitor is asked how far it is, and how many times before giving up (2 h).
const COPY_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);
const COPY_MAX_POLLS: u32 = 7_200;

impl OneDriveFileSystemProvider {
    /// Polls a Graph copy monitor (a pre-authorised URL: no credentials are sent to it) until the
    /// copy completed (`true`) or failed (`false`).
    async fn wait_for_copy(
        &self,
        monitor: &Url,
        size: u64,
        control: &CopyControl,
        cancellation: &CancellationToken,
    ) -> Result<bool, VfsError> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Monitor {
            status: String,
            #[serde(default)]
            percentage_complete: f64,
        }
        let mut reported = 0;
        let mut report = |copied: u64| {
            control.add_written(copied.saturating_sub(reported));
            reported = reported.max(copied);
        };
        for _ in 0..COPY_MAX_POLLS {
            sleep_cancellably(COPY_POLL_INTERVAL, cancellation).await?;
            let response = send_with_retry(
                || self.http.get(monitor.clone()),
                RetryClass::Idempotent,
                &self.config.retry,
                cancellation,
            )
            .await?;
            if !response.status().is_success() {
                return Ok(false);
            }
            let Ok(state) = response.json::<Monitor>().await else {
                return Ok(false);
            };
            let fraction = (state.percentage_complete / 100.0).clamp(0.0, 1.0);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss,
                reason = "a progress estimate between zero and the size"
            )]
            report((size as f64 * fraction) as u64);
            match state.status.as_str() {
                "completed" => {
                    report(size);
                    return Ok(true);
                }
                "failed" => return Ok(false),
                _ => {}
            }
        }
        Err(VfsError::Io {
            message: "the OneDrive copy did not finish in time".to_owned(),
        })
    }

    async fn reject_existing_unless_overwrite(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: &CancellationToken,
    ) -> Result<(), VfsError> {
        if !options.overwrite
            && self
                .inspect(&entry_ref(destination.clone()), cancellation.clone())
                .await
                .is_ok()
        {
            return Err(VfsError::AlreadyExists {
                location: destination.uri.clone(),
            });
        }
        Ok(())
    }
}

fn entry_ref(location: Location) -> EntryRef {
    EntryRef {
        id: EntryId::new(),
        location,
    }
}

fn cancelled(cancellation: &CancellationToken) -> Result<(), VfsError> {
    if cancellation.is_cancelled() {
        Err(VfsError::Cancelled)
    } else {
        Ok(())
    }
}
