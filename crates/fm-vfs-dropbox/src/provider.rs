//! [`DropboxFileSystemProvider`]: the `FileSystemProvider` implementation (task 0509).
//!
//! ## Capability choices
//!
//! `LIST`, `READ`, `WRITE`, `CREATE_DIRECTORY`, `RENAME`, `MOVE`, `TRASH`, `SERVER_SIDE_COPY`
//! (`copy_v2`) and `RANDOM_ACCESS` (ranged downloads) are real. `DELETE` is not advertised:
//! `delete_v2` always keeps the item recoverable for a while, and a permanent delete exists only
//! for some account types, so a caller that asks for one is refused instead of being given a
//! softer guarantee. `WATCH` is not advertised: `list_folder/longpoll` is not used yet.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fm_domain::{EntryId, EntryKind, EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    ChangeTracking, CopyCommitOptions, DirectoryPage, EntryRef, FileSystemProvider, ListOptions,
    ProviderCapabilities, ProviderChangeStream, ProviderReadStream, ProviderWriteStream,
    RemoveOptions, StreamTuning, TransferCapabilities, TransferEndpoint, VfsError, WriteOptions,
};
use futures::TryStreamExt;
use reqwest::header::AUTHORIZATION;
use tokio_util::io::StreamReader;
use tokio_util::sync::CancellationToken;

use crate::api::{
    DROPBOX_PROVIDER, DropboxConfig, FolderPage, Metadata, api_arg, bearer, map_failure,
    send_with_retry,
};
use crate::upload::{self, UPLOAD_CHUNK_BYTES, UploadJob};
use crate::{DropboxAccessToken, DropboxConnectionResolver};

/// The most entries Dropbox returns for one `list_folder`.
const MAX_LIST_LIMIT: usize = 2000;

/// Dropbox `FileSystemProvider` (task 0509).
pub struct DropboxFileSystemProvider {
    resolver: Arc<dyn DropboxConnectionResolver>,
    http: reqwest::Client,
    config: DropboxConfig,
}

struct Parsed {
    connection_id: String,
    /// The Dropbox path: empty for the root, otherwise `/a/b`.
    path: String,
}

impl DropboxFileSystemProvider {
    /// A provider against the production Dropbox API.
    #[must_use]
    pub fn new(resolver: Arc<dyn DropboxConnectionResolver>) -> Self {
        Self::with_config(resolver, DropboxConfig::default())
    }

    /// A provider against explicit endpoints, for fixtures and tests.
    #[must_use]
    pub fn with_config(
        resolver: Arc<dyn DropboxConnectionResolver>,
        config: DropboxConfig,
    ) -> Self {
        Self {
            resolver,
            // Redirects are never followed: a token must not follow one to another host.
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("a minimal reqwest client configuration always builds"),
            config,
        }
    }

    fn parse(location: &Location) -> Result<Parsed, VfsError> {
        if location.provider_id.as_str() != DROPBOX_PROVIDER {
            return Err(invalid(location));
        }
        let remainder = location
            .uri
            .strip_prefix("dropbox://")
            .ok_or_else(|| invalid(location))?;
        let (connection_id, path) = remainder.split_once('/').ok_or_else(|| invalid(location))?;
        if connection_id.is_empty() {
            return Err(invalid(location));
        }
        let mut dropbox_path = String::new();
        for segment in path.split('/').filter(|segment| !segment.is_empty()) {
            let decoded = percent_encoding::percent_decode_str(segment)
                .decode_utf8()
                .map_err(|_| invalid(location))?;
            dropbox_path.push('/');
            dropbox_path.push_str(&decoded);
        }
        Ok(Parsed {
            connection_id: connection_id.to_owned(),
            path: dropbox_path,
        })
    }

    async fn token(&self, parsed: &Parsed) -> Result<DropboxAccessToken, VfsError> {
        self.resolver.resolve(&parsed.connection_id).await
    }

    /// Calls an RPC endpoint with a JSON body and returns the response on success.
    async fn rpc(
        &self,
        token: &DropboxAccessToken,
        endpoint: &str,
        body: &serde_json::Value,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<reqwest::Response, VfsError> {
        let url = self.config.rpc(endpoint);
        let response = send_with_retry(
            || {
                self.http
                    .post(&url)
                    .header(AUTHORIZATION, bearer(token))
                    .json(body)
            },
            true,
            &self.config.retry,
            cancellation,
        )
        .await?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(map_failure(response, location_uri).await)
        }
    }

    async fn rpc_json<T: serde::de::DeserializeOwned>(
        &self,
        token: &DropboxAccessToken,
        endpoint: &str,
        body: &serde_json::Value,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<T, VfsError> {
        self.rpc(token, endpoint, body, location_uri, cancellation)
            .await?
            .json::<T>()
            .await
            .map_err(|_| VfsError::Io {
                message: "Dropbox returned a response this provider could not parse".to_owned(),
            })
    }

    async fn metadata_of(
        &self,
        token: &DropboxAccessToken,
        path: &str,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<Metadata, VfsError> {
        self.rpc_json(
            token,
            "files/get_metadata",
            &serde_json::json!({ "path": path }),
            location_uri,
            cancellation,
        )
        .await
    }

    fn summary(location: Location, metadata: &Metadata) -> EntrySummary {
        let is_file = !metadata.is_folder();
        let name = metadata.name.clone();
        EntrySummary {
            id: entry_id_for(&location),
            extension: is_file
                .then(|| {
                    std::path::Path::new(&name)
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .map(str::to_owned)
                })
                .flatten(),
            hidden: name.starts_with('.'),
            name,
            location,
            size: is_file.then_some(metadata.size.unwrap_or(0)),
            modified_at: metadata
                .server_modified
                .as_deref()
                .or(metadata.client_modified.as_deref())
                .and_then(timestamp),
            created_at: None,
            read_only: false,
            kind: if is_file {
                EntryKind::File
            } else {
                EntryKind::Directory
            },
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        }
    }

    async fn download(
        &self,
        entry: &EntryRef,
        range: Option<(u64, Option<u64>)>,
        cancellation: &CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        check(cancellation)?;
        let parsed = Self::parse(&entry.location)?;
        if parsed.path.is_empty() {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        }
        let token = self.token(&parsed).await?;
        let url = self.config.content("files/download");
        let arg = api_arg(&serde_json::json!({ "path": parsed.path }));
        let range_header = range.map(|(offset, length)| match length {
            Some(length) => format!("bytes={offset}-{}", offset + length.saturating_sub(1)),
            None => format!("bytes={offset}-"),
        });
        let response = send_with_retry(
            || {
                let mut request = self
                    .http
                    .post(&url)
                    .header(AUTHORIZATION, bearer(&token))
                    .header("Dropbox-API-Arg", &arg);
                if let Some(range) = &range_header {
                    request = request.header(reqwest::header::RANGE, range);
                }
                request
            },
            true,
            &self.config.retry,
            cancellation,
        )
        .await?;
        let status = response.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            return Ok(Box::pin(tokio::io::empty()));
        }
        if !status.is_success() {
            return Err(map_failure(response, &entry.location.uri).await);
        }
        let stream = response.bytes_stream().map_err(std::io::Error::other);
        Ok(Box::pin(StreamReader::new(stream)))
    }

    async fn start_upload(
        &self,
        destination: &Location,
        options: WriteOptions,
        expected_size: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        check(&cancellation)?;
        let parsed = Self::parse(destination)?;
        if parsed.path.is_empty() {
            return Err(VfsError::IsADirectory {
                location: destination.uri.clone(),
            });
        }
        let token = self.token(&parsed).await?;
        if !options.overwrite {
            // The conflict is reported now, as a typed error, rather than when the stream closes.
            match self
                .metadata_of(&token, &parsed.path, &destination.uri, &cancellation)
                .await
            {
                Ok(_) => {
                    return Err(VfsError::AlreadyExists {
                        location: destination.uri.clone(),
                    });
                }
                Err(VfsError::NotFound { .. }) => {}
                Err(other) => return Err(other),
            }
        }
        Ok(upload::spawn(UploadJob {
            http: self.http.clone(),
            config: self.config.clone(),
            token,
            path: parsed.path,
            overwrite: options.overwrite,
            expected_size,
            cancellation,
            destination_uri: destination.uri.clone(),
        }))
    }
}

#[async_trait]
impl FileSystemProvider for DropboxFileSystemProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(DROPBOX_PROVIDER)
    }

    fn schemes(&self) -> &'static [&'static str] {
        &["dropbox"]
    }

    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        fm_vfs::validate_connection_location(location, DROPBOX_PROVIDER, self.schemes(), true)?;
        Self::parse(location).map(|_| ())
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::LIST
            | ProviderCapabilities::READ
            | ProviderCapabilities::WRITE
            | ProviderCapabilities::CREATE_DIRECTORY
            | ProviderCapabilities::RENAME
            | ProviderCapabilities::MOVE
            | ProviderCapabilities::TRASH
            | ProviderCapabilities::SERVER_SIDE_COPY
            | ProviderCapabilities::RANDOM_ACCESS
    }

    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        let parsed = Self::parse(location)?;
        Ok(TransferCapabilities {
            endpoint: TransferEndpoint::new(format!("{DROPBOX_PROVIDER}:{}", parsed.connection_id)),
            server_side_copy: true,
            server_side_move: true,
            sized_upload: true,
            resumable_download: true,
            random_read: true,
            random_write: false,
            tuning: StreamTuning::new(UPLOAD_CHUNK_BYTES as u32, 2),
        })
    }

    fn change_tracking(&self) -> ChangeTracking {
        ChangeTracking::Poll {
            interval: std::time::Duration::from_secs(30),
        }
    }

    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        check(&cancellation)?;
        if options.page_size == 0 {
            return Err(invalid(location));
        }
        let parsed = Self::parse(location)?;
        let token = self.token(&parsed).await?;
        let page: FolderPage = match &options.continuation_token {
            Some(cursor) => {
                self.rpc_json(
                    &token,
                    "files/list_folder/continue",
                    &serde_json::json!({ "cursor": cursor }),
                    &location.uri,
                    &cancellation,
                )
                .await?
            }
            None => {
                self.rpc_json(
                    &token,
                    "files/list_folder",
                    &serde_json::json!({
                        "path": parsed.path,
                        "recursive": false,
                        "include_deleted": false,
                        "limit": options.page_size.min(MAX_LIST_LIMIT),
                    }),
                    &location.uri,
                    &cancellation,
                )
                .await?
            }
        };
        let mut entries = Vec::with_capacity(page.entries.len());
        for metadata in page
            .entries
            .iter()
            .filter(|metadata| metadata.tag == "file" || metadata.tag == "folder")
        {
            let child = location
                .join(&metadata.name)
                .map_err(|_| invalid(location))?;
            entries.push(Self::summary(child, metadata));
        }
        Ok(DirectoryPage {
            entries,
            total_known_entries: None,
            has_more: page.has_more,
            continuation_token: page.has_more.then_some(page.cursor),
        })
    }

    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        check(&cancellation)?;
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
        check(&cancellation)?;
        let parsed = Self::parse(&entry.location)?;
        let token = self.token(&parsed).await?;
        if parsed.path.is_empty() {
            return Ok(Self::summary(
                entry.location.clone(),
                &Metadata {
                    tag: "folder".to_owned(),
                    name: String::new(),
                    size: None,
                    client_modified: None,
                    server_modified: None,
                    content_hash: None,
                },
            ));
        }
        let metadata = self
            .metadata_of(&token, &parsed.path, &entry.location.uri, &cancellation)
            .await?;
        Ok(Self::summary(entry.location.clone(), &metadata))
    }

    async fn identity(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::FileIdentity, VfsError> {
        check(&cancellation)?;
        let parsed = Self::parse(&entry.location)?;
        if parsed.path.is_empty() {
            let summary = self.inspect(entry, cancellation).await?;
            return Ok(fm_vfs::FileIdentity::new(&summary, None));
        }
        let token = self.token(&parsed).await?;
        let metadata = self
            .metadata_of(&token, &parsed.path, &entry.location.uri, &cancellation)
            .await?;
        let summary = Self::summary(entry.location.clone(), &metadata);
        Ok(fm_vfs::FileIdentity::new(&summary, metadata.content_hash))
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
        check(&cancellation)?;
        let child = location
            .join(name)
            .map_err(|error| join_error(error, location))?;
        let parsed = Self::parse(&child)?;
        let token = self.token(&parsed).await?;
        self.rpc(
            &token,
            "files/create_folder_v2",
            &serde_json::json!({ "path": parsed.path, "autorename": false }),
            &child.uri,
            &cancellation,
        )
        .await?;
        Ok(entry_ref(child))
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        check(&cancellation)?;
        let from = Self::parse(&source.location)?;
        let to = Self::parse(destination)?;
        if from.connection_id != to.connection_id || from.path.is_empty() || to.path.is_empty() {
            return Err(invalid(destination));
        }
        let token = self.token(&from).await?;
        self.rpc(
            &token,
            "files/move_v2",
            &serde_json::json!({
                "from_path": from.path,
                "to_path": to.path,
                "autorename": false,
            }),
            &destination.uri,
            &cancellation,
        )
        .await?;
        Ok(entry_ref(destination.clone()))
    }

    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        check(&cancellation)?;
        if !options.use_trash {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::DELETE,
            });
        }
        let parsed = Self::parse(&entry.location)?;
        if parsed.path.is_empty() {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::DELETE,
            });
        }
        let token = self.token(&parsed).await?;
        if !options.recursive {
            // `delete_v2` removes a whole tree; a caller that did not ask for that is refused.
            let probe = self
                .rpc_json::<FolderPage>(
                    &token,
                    "files/list_folder",
                    &serde_json::json!({ "path": parsed.path, "limit": 1 }),
                    &entry.location.uri,
                    &cancellation,
                )
                .await;
            match probe {
                Ok(page) if !page.entries.is_empty() => {
                    return Err(VfsError::Io {
                        message: "the folder is not empty".to_owned(),
                    });
                }
                // A file is not listable (`not_folder`): fine; a missing path is already gone.
                Ok(_) | Err(VfsError::NotADirectory { .. }) => {}
                Err(VfsError::NotFound { .. }) => return Ok(()),
                Err(other) => return Err(other),
            }
        }
        match self
            .rpc(
                &token,
                "files/delete_v2",
                &serde_json::json!({ "path": parsed.path }),
                &entry.location.uri,
                &cancellation,
            )
            .await
        {
            Ok(_) | Err(VfsError::NotFound { .. }) => Ok(()),
            Err(other) => Err(other),
        }
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.download(entry, None, &cancellation).await
    }

    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        if length == Some(0) {
            return Ok(Box::pin(tokio::io::empty()));
        }
        self.download(entry, Some((offset, length)), &cancellation)
            .await
    }

    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        self.start_upload(destination, options, None, cancellation)
            .await
    }

    async fn open_write_sized(
        &self,
        destination: &Location,
        options: WriteOptions,
        expected_size: u64,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        self.start_upload(destination, options, Some(expected_size), cancellation)
            .await
    }

    async fn server_side_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        check(&cancellation)?;
        let from = Self::parse(&source.location)?;
        let to = Self::parse(temporary)?;
        if from.connection_id != to.connection_id || from.path.is_empty() || to.path.is_empty() {
            return Ok(false);
        }
        let token = self.token(&from).await?;
        let copied = self
            .rpc(
                &token,
                "files/copy_v2",
                &serde_json::json!({
                    "from_path": from.path,
                    "to_path": to.path,
                    "autorename": false,
                }),
                &temporary.uri,
                &cancellation,
            )
            .await;
        match copied {
            Ok(_) => Ok(true),
            // Anything Dropbox refuses falls back to the streaming path.
            Err(VfsError::Cancelled) => Err(VfsError::Cancelled),
            Err(_) => Ok(false),
        }
    }

    async fn commit_copy(
        &self,
        _source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        check(&cancellation)?;
        let existing = self
            .inspect(&entry_ref(destination.clone()), cancellation.clone())
            .await;
        if existing.is_ok() {
            if !options.overwrite {
                return Err(VfsError::AlreadyExists {
                    location: destination.uri.clone(),
                });
            }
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

    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        self.remove(
            &entry_ref(temporary.clone()),
            RemoveOptions {
                recursive: true,
                use_trash: true,
            },
            cancellation,
        )
        .await
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WATCH,
        })
    }

    async fn same_filesystem(
        &self,
        source: &EntryRef,
        destination_directory: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        check(&cancellation)?;
        let from = Self::parse(&source.location)?;
        let to = Self::parse(destination_directory)?;
        Ok(from.connection_id == to.connection_id)
    }
}

fn timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|parsed| parsed.with_timezone(&Utc))
}

fn entry_id_for(location: &Location) -> EntryId {
    EntryId::from(uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        location.uri.as_bytes(),
    ))
}

fn entry_ref(location: Location) -> EntryRef {
    EntryRef {
        id: entry_id_for(&location),
        location,
    }
}

fn invalid(location: &Location) -> VfsError {
    VfsError::InvalidLocation {
        location: location.uri.clone(),
    }
}

fn join_error(error: fm_domain::LocationError, location: &Location) -> VfsError {
    match error {
        fm_domain::LocationError::EmptySegment => VfsError::EmptyName,
        fm_domain::LocationError::InvalidName(_) => VfsError::PathTraversalName,
        fm_domain::LocationError::NullByte => VfsError::InvalidNameCharacters,
        fm_domain::LocationError::ReservedWindowsName(_) => VfsError::ReservedName,
        _ => invalid(location),
    }
}

fn check(cancellation: &CancellationToken) -> Result<(), VfsError> {
    if cancellation.is_cancelled() {
        Err(VfsError::Cancelled)
    } else {
        Ok(())
    }
}
