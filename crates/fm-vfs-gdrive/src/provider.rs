//! [`GoogleDriveFileSystemProvider`]: the `FileSystemProvider` implementation (task 0509).
//!
//! ## Capability choices
//!
//! `LIST`, `READ`, `WRITE`, `CREATE_DIRECTORY`, `RENAME`, `MOVE`, `TRASH`, `DELETE`,
//! `RANDOM_ACCESS` (ranged downloads of real files) and `CHECKSUM` (`md5Checksum`) are real.
//! `SERVER_SIDE_COPY` and `WATCH` are not advertised: the `files.copy` and `changes` endpoints
//! are not used yet, and a copy streams through the application.
//!
//! ## Paths
//!
//! A location holds display names. Each step of a path lists the folder it is in (all pages),
//! numbers duplicates with [`crate::disambiguate`] and picks the match, so a path of depth `n`
//! costs `n` listings. Nothing is cached between calls.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fm_domain::{EntryId, EntryKind, EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    ChangeTracking, CopyCommitOptions, DirectoryPage, EntryRef, FileSystemProvider, ListOptions,
    NativeHash, ProviderCapabilities, ProviderChangeStream, ProviderReadStream,
    ProviderWriteStream, RemoveOptions, StreamTuning, TransferCapabilities, TransferEndpoint,
    VfsError, WriteOptions,
};
use futures::TryStreamExt;
use reqwest::header::AUTHORIZATION;
use tokio_util::io::StreamReader;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::api::{
    DriveConfig, DriveFile, DriveList, FILE_FIELDS, FOLDER_MIME, FileList, GDRIVE_PROVIDER, bearer,
    map_status, send_with_retry,
};
use crate::upload::{self, UPLOAD_CHUNK_BYTES, UploadJob};
use crate::{
    DriveAccessToken, DriveConnectionResolver, DriveName, ExportFormat, ExportPreference,
    disambiguate, export_format, exported_name,
};

const MY_DRIVE: &str = "My Drive";
const SHARED_WITH_ME: &str = "Shared with me";

/// Google Drive `FileSystemProvider` (task 0509).
pub struct GoogleDriveFileSystemProvider {
    resolver: Arc<dyn DriveConnectionResolver>,
    http: reqwest::Client,
    config: DriveConfig,
}

/// What a path step can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    /// The connection's root, which lists My Drive, Shared with me and the shared drives.
    Root,
    /// The virtual folder of items others shared with the account.
    SharedWithMe,
    /// A real folder, My Drive or a shared drive's root.
    Folder,
    /// A file, possibly a Google document that is exported when read.
    File,
}

/// One resolved item.
#[derive(Debug, Clone)]
struct Node {
    kind: NodeKind,
    /// The file or folder id; empty for the two virtual folders.
    id: String,
    shown_name: String,
    file: Option<DriveFile>,
    export: Option<ExportFormat>,
    /// The folder this item was listed in (the id to move away from).
    parent_id: Option<String>,
}

impl Node {
    fn is_directory(&self) -> bool {
        matches!(
            self.kind,
            NodeKind::Root | NodeKind::SharedWithMe | NodeKind::Folder
        )
    }

    fn virtual_folder(kind: NodeKind, name: &str) -> Self {
        Self {
            kind,
            id: String::new(),
            shown_name: name.to_owned(),
            file: None,
            export: None,
            parent_id: None,
        }
    }
}

/// A connection's token and export choice, fetched once per operation.
struct Session {
    token: DriveAccessToken,
    preference: ExportPreference,
}

struct Parsed {
    connection_id: String,
    segments: Vec<String>,
}

impl GoogleDriveFileSystemProvider {
    /// A provider against the production Google API.
    #[must_use]
    pub fn new(resolver: Arc<dyn DriveConnectionResolver>) -> Self {
        Self::with_config(resolver, DriveConfig::default())
    }

    /// A provider against an explicit endpoint, for fixtures and tests.
    #[must_use]
    pub fn with_config(resolver: Arc<dyn DriveConnectionResolver>, config: DriveConfig) -> Self {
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
        if location.provider_id.as_str() != GDRIVE_PROVIDER {
            return Err(invalid(location));
        }
        let remainder = location
            .uri
            .strip_prefix("gdrive://")
            .ok_or_else(|| invalid(location))?;
        let (connection_id, path) = remainder.split_once('/').ok_or_else(|| invalid(location))?;
        if connection_id.is_empty() {
            return Err(invalid(location));
        }
        let segments = path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(|segment| {
                percent_encoding::percent_decode_str(segment)
                    .decode_utf8()
                    .map(std::borrow::Cow::into_owned)
                    .map_err(|_| invalid(location))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Parsed {
            connection_id: connection_id.to_owned(),
            segments,
        })
    }

    async fn session(&self, location: &Location) -> Result<(Session, Parsed), VfsError> {
        let parsed = Self::parse(location)?;
        let token = self.resolver.resolve(&parsed.connection_id).await?;
        let preference = self
            .resolver
            .export_preference(&parsed.connection_id)
            .await?;
        Ok((Session { token, preference }, parsed))
    }

    fn url(&self, base: &str, query: &[(&str, &str)]) -> Result<Url, VfsError> {
        let mut url = Url::parse(base).map_err(|_| VfsError::Io {
            message: "the configured Google Drive endpoint is not a valid URL".to_owned(),
        })?;
        url.query_pairs_mut().extend_pairs(query);
        Ok(url)
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        session: &Session,
        url: Url,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<T, VfsError> {
        let response = send_with_retry(
            || {
                self.http
                    .get(url.clone())
                    .header(AUTHORIZATION, bearer(&session.token))
            },
            true,
            &self.config.retry,
            cancellation,
        )
        .await?;
        if !response.status().is_success() {
            return Err(map_status(response.status(), location_uri));
        }
        response.json::<T>().await.map_err(|_| VfsError::Io {
            message: "Google Drive returned a response this provider could not parse".to_owned(),
        })
    }

    /// Sends a JSON body with `method` and parses the file in the answer.
    async fn send_json(
        &self,
        session: &Session,
        method: reqwest::Method,
        url: Url,
        body: &serde_json::Value,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<DriveFile, VfsError> {
        let response = send_with_retry(
            || {
                self.http
                    .request(method.clone(), url.clone())
                    .header(AUTHORIZATION, bearer(&session.token))
                    .json(body)
            },
            // A create is not repeated after a dropped connection; a patch or delete is.
            method != reqwest::Method::POST,
            &self.config.retry,
            cancellation,
        )
        .await?;
        if !response.status().is_success() {
            return Err(map_status(response.status(), location_uri));
        }
        response
            .json::<DriveFile>()
            .await
            .map_err(|_| VfsError::Io {
                message: "Google Drive returned a response this provider could not parse"
                    .to_owned(),
            })
    }

    /// Every file of a `files.list` query, across pages.
    async fn list_files(
        &self,
        session: &Session,
        query: &str,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<DriveFile>, VfsError> {
        let fields = format!("nextPageToken,files({FILE_FIELDS})");
        let mut files = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut params = vec![
                ("q", query),
                ("fields", fields.as_str()),
                ("pageSize", "1000"),
                ("supportsAllDrives", "true"),
                ("includeItemsFromAllDrives", "true"),
                ("corpora", "allDrives"),
            ];
            if let Some(token) = page_token.as_deref() {
                params.push(("pageToken", token));
            }
            let url = self.url(&self.config.files_url(), &params)?;
            let page: FileList = self
                .get_json(session, url, location_uri, cancellation)
                .await?;
            files.extend(page.files);
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => return Ok(files),
            }
        }
    }

    async fn list_shared_drives(
        &self,
        session: &Session,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<crate::api::SharedDrive>, VfsError> {
        let mut drives = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut params = vec![
                ("pageSize", "100"),
                ("fields", "nextPageToken,drives(id,name)"),
            ];
            if let Some(token) = page_token.as_deref() {
                params.push(("pageToken", token));
            }
            let url = self.url(&self.config.drives_url(), &params)?;
            let page: DriveList = self
                .get_json(session, url, location_uri, cancellation)
                .await?;
            drives.extend(page.drives);
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => return Ok(drives),
            }
        }
    }

    /// The children of a directory node, named the way they are shown.
    async fn children(
        &self,
        session: &Session,
        node: &Node,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<Node>, VfsError> {
        match node.kind {
            NodeKind::File => Err(VfsError::NotADirectory {
                location: location_uri.to_owned(),
            }),
            NodeKind::Root => {
                let mut entries = vec![
                    (
                        Node {
                            kind: NodeKind::Folder,
                            id: "root".to_owned(),
                            shown_name: MY_DRIVE.to_owned(),
                            file: None,
                            export: None,
                            parent_id: None,
                        },
                        String::new(),
                    ),
                    (
                        Node::virtual_folder(NodeKind::SharedWithMe, SHARED_WITH_ME),
                        String::new(),
                    ),
                ];
                for drive in self
                    .list_shared_drives(session, location_uri, cancellation)
                    .await?
                {
                    entries.push((
                        Node {
                            kind: NodeKind::Folder,
                            id: drive.id.clone(),
                            shown_name: sanitize(&drive.name),
                            file: None,
                            export: None,
                            parent_id: None,
                        },
                        drive.id,
                    ));
                }
                Ok(name_uniquely(entries))
            }
            NodeKind::SharedWithMe => {
                let files = self
                    .list_files(
                        session,
                        "sharedWithMe = true and trashed = false",
                        location_uri,
                        cancellation,
                    )
                    .await?;
                Ok(nodes_of(files, session.preference, None))
            }
            NodeKind::Folder => {
                let query = format!("'{}' in parents and trashed = false", node.id);
                let files = self
                    .list_files(session, &query, location_uri, cancellation)
                    .await?;
                Ok(nodes_of(files, session.preference, Some(&node.id)))
            }
        }
    }

    /// Walks `segments` from the root.
    async fn walk(
        &self,
        session: &Session,
        segments: &[String],
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Node, VfsError> {
        let mut current = Node::virtual_folder(NodeKind::Root, "");
        for segment in segments {
            if cancellation.is_cancelled() {
                return Err(VfsError::Cancelled);
            }
            let children = self
                .children(session, &current, &location.uri, cancellation)
                .await?;
            current = children
                .into_iter()
                .find(|child| &child.shown_name == segment)
                .ok_or_else(|| VfsError::NotFound {
                    location: location.uri.clone(),
                })?;
        }
        Ok(current)
    }

    async fn resolve(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<(Session, Node), VfsError> {
        check(cancellation)?;
        let (session, parsed) = self.session(location).await?;
        let node = self
            .walk(&session, &parsed.segments, location, cancellation)
            .await?;
        Ok((session, node))
    }

    /// The parent directory node and the final name of `location`, for creating or moving.
    async fn parent_and_name(
        &self,
        session: &Session,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<(Node, String), VfsError> {
        let parsed = Self::parse(location)?;
        let (name, parent_segments) = parsed
            .segments
            .split_last()
            .ok_or_else(|| invalid(location))?;
        let parent = self
            .walk(session, parent_segments, location, cancellation)
            .await?;
        Ok((parent, name.clone()))
    }

    fn summary(&self, location: Location, node: &Node) -> EntrySummary {
        let is_file = node.kind == NodeKind::File;
        let file = node.file.as_ref();
        let name = node.shown_name.clone();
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
            size: file
                .filter(|_| is_file && node.export.is_none())
                .and_then(DriveFile::byte_size),
            modified_at: file
                .and_then(|file| file.modified_time.as_deref())
                .and_then(timestamp),
            created_at: file
                .and_then(|file| file.created_time.as_deref())
                .and_then(timestamp),
            read_only: node.export.is_some(),
            kind: if is_file {
                EntryKind::File
            } else {
                EntryKind::Directory
            },
            mime_type: node
                .export
                .map(|format| format.mime_type.to_owned())
                .or_else(|| {
                    file.filter(|_| is_file)
                        .map(|file| file.mime_type.clone())
                        .filter(|mime| !mime.is_empty())
                }),
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        }
    }

    /// The response for the bytes of a file: the original, or the export of a Google document.
    async fn download(
        &self,
        session: &Session,
        node: &Node,
        range: Option<(u64, Option<u64>)>,
        location_uri: &str,
        cancellation: &CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        if node.kind != NodeKind::File {
            return Err(VfsError::IsADirectory {
                location: location_uri.to_owned(),
            });
        }
        let url =
            match node.export {
                Some(format) => self.url(
                    &format!("{}/{}/export", self.config.files_url(), node.id),
                    &[("mimeType", format.mime_type)],
                )?,
                None => {
                    if node.file.as_ref().is_some_and(|file| {
                        file.mime_type.starts_with("application/vnd.google-apps.")
                    }) {
                        return Err(VfsError::UnsupportedCapability {
                            capability: ProviderCapabilities::READ,
                        });
                    }
                    self.url(
                        &format!("{}/{}", self.config.files_url(), node.id),
                        &[("alt", "media"), ("supportsAllDrives", "true")],
                    )?
                }
            };
        let range_header = range.map(|(offset, length)| match length {
            Some(length) => format!("bytes={offset}-{}", offset + length.saturating_sub(1)),
            None => format!("bytes={offset}-"),
        });
        let response = send_with_retry(
            || {
                let mut request = self
                    .http
                    .get(url.clone())
                    .header(AUTHORIZATION, bearer(&session.token));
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
            return Err(map_status(status, location_uri));
        }
        let stream = response.bytes_stream().map_err(std::io::Error::other);
        Ok(Box::pin(StreamReader::new(stream)))
    }
}

#[async_trait]
impl FileSystemProvider for GoogleDriveFileSystemProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(GDRIVE_PROVIDER)
    }

    fn schemes(&self) -> &'static [&'static str] {
        &["gdrive"]
    }

    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        fm_vfs::validate_connection_location(location, GDRIVE_PROVIDER, self.schemes(), true)?;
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
            | ProviderCapabilities::DELETE
            | ProviderCapabilities::RANDOM_ACCESS
            | ProviderCapabilities::CHECKSUM
    }

    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        let parsed = Self::parse(location)?;
        Ok(TransferCapabilities {
            endpoint: TransferEndpoint::new(format!("{GDRIVE_PROVIDER}:{}", parsed.connection_id)),
            server_side_copy: false,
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

    fn native_hash_algorithms(&self) -> &'static [fm_vfs::HashAlgorithm] {
        &[fm_vfs::HashAlgorithm::Md5]
    }

    async fn native_hash(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<NativeHash>, VfsError> {
        let (_, node) = self.resolve(file, &cancellation).await?;
        Ok(node
            .file
            .as_ref()
            .and_then(|file| file.md5_checksum.as_deref())
            .and_then(fm_vfs::decode_hex)
            .map(|value| NativeHash {
                algorithm: fm_vfs::HashAlgorithm::Md5,
                value,
            }))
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
        let (session, node) = self.resolve(location, &cancellation).await?;
        let children = self
            .children(&session, &node, &location.uri, &cancellation)
            .await?;
        let mut entries = Vec::with_capacity(children.len());
        for child in &children {
            let child_location = location
                .join(&child.shown_name)
                .map_err(|_| invalid(location))?;
            entries.push(self.summary(child_location, child));
        }
        let total = entries.len() as u64;
        // A folder is always read whole: numbering duplicates needs every name.
        Ok(DirectoryPage {
            entries,
            total_known_entries: Some(total),
            has_more: false,
            continuation_token: None,
        })
    }

    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        let (_, node) = self.resolve(&entry.location, &cancellation).await?;
        let mut checksums = BTreeMap::new();
        if let Some(md5) = node
            .file
            .as_ref()
            .and_then(|file| file.md5_checksum.clone())
        {
            checksums.insert("md5".to_owned(), md5);
        }
        Ok(EntryMetadata {
            entry_id: entry.id,
            permissions: None,
            ownership: None,
            extended_attributes: BTreeMap::new(),
            checksums,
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
        let (_, node) = self.resolve(&entry.location, &cancellation).await?;
        Ok(self.summary(entry.location.clone(), &node))
    }

    async fn identity(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::FileIdentity, VfsError> {
        let (_, node) = self.resolve(&entry.location, &cancellation).await?;
        let revision = node
            .file
            .as_ref()
            .and_then(|file| file.md5_checksum.clone());
        Ok(fm_vfs::FileIdentity::new(
            &self.summary(entry.location.clone(), &node),
            revision,
        ))
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        let (session, node) = self.resolve(&entry.location, &cancellation).await?;
        if node.kind != NodeKind::File {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        }
        if node.export.is_some() {
            // A Google document has no stored size: it is known after the export, so it is
            // counted by reading it once.
            let mut stream = self
                .download(&session, &node, None, &entry.location.uri, &cancellation)
                .await?;
            return tokio::io::copy(&mut stream, &mut tokio::io::sink())
                .await
                .map_err(|error| VfsError::Io {
                    message: error.to_string(),
                });
        }
        node.file
            .as_ref()
            .and_then(DriveFile::byte_size)
            .ok_or_else(|| VfsError::Io {
                message: "Google Drive reported no size for this file".to_owned(),
            })
    }

    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let (session, parent) = self.resolve(location, &cancellation).await?;
        let child_location = location
            .join(name)
            .map_err(|error| join_error(error, location))?;
        if parent.kind != NodeKind::Folder {
            return Err(if parent.is_directory() {
                VfsError::UnsupportedCapability {
                    capability: ProviderCapabilities::CREATE_DIRECTORY,
                }
            } else {
                VfsError::NotADirectory {
                    location: location.uri.clone(),
                }
            });
        }
        let siblings = self
            .children(&session, &parent, &location.uri, &cancellation)
            .await?;
        if siblings.iter().any(|sibling| sibling.shown_name == name) {
            return Err(VfsError::AlreadyExists {
                location: child_location.uri,
            });
        }
        let url = self.url(
            &self.config.files_url(),
            &[("supportsAllDrives", "true"), ("fields", FILE_FIELDS)],
        )?;
        self.send_json(
            &session,
            reqwest::Method::POST,
            url,
            &serde_json::json!({ "name": name, "mimeType": FOLDER_MIME, "parents": [parent.id] }),
            &child_location.uri,
            &cancellation,
        )
        .await?;
        Ok(entry_ref(child_location))
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let (session, node) = self.resolve(&source.location, &cancellation).await?;
        let Some(old_parent) = node.parent_id.clone() else {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::RENAME,
            });
        };
        let (new_parent, new_name) = self
            .parent_and_name(&session, destination, &cancellation)
            .await?;
        if new_parent.kind != NodeKind::Folder {
            return Err(VfsError::NotADirectory {
                location: destination.uri.clone(),
            });
        }
        let siblings = self
            .children(&session, &new_parent, &destination.uri, &cancellation)
            .await?;
        if siblings
            .iter()
            .any(|sibling| sibling.shown_name == new_name && sibling.id != node.id)
        {
            return Err(VfsError::AlreadyExists {
                location: destination.uri.clone(),
            });
        }
        // A Google document is shown with its export extension; the stored name has none.
        let stored_name = match node.export {
            Some(format) => new_name
                .strip_suffix(&format!(".{}", format.extension))
                .unwrap_or(&new_name)
                .to_owned(),
            None => new_name,
        };
        let mut params = vec![("supportsAllDrives", "true"), ("fields", FILE_FIELDS)];
        if new_parent.id != old_parent {
            params.push(("addParents", new_parent.id.as_str()));
            params.push(("removeParents", old_parent.as_str()));
        }
        let url = self.url(&format!("{}/{}", self.config.files_url(), node.id), &params)?;
        self.send_json(
            &session,
            reqwest::Method::PATCH,
            url,
            &serde_json::json!({ "name": stored_name }),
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
        let (session, node) = match self.resolve(&entry.location, &cancellation).await {
            Ok(resolved) => resolved,
            Err(VfsError::NotFound { .. }) => return Ok(()),
            Err(other) => return Err(other),
        };
        if node.parent_id.is_none() {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::DELETE,
            });
        }
        if node.kind == NodeKind::Folder && !options.recursive {
            let children = self
                .children(&session, &node, &entry.location.uri, &cancellation)
                .await?;
            if !children.is_empty() {
                return Err(VfsError::Io {
                    message: "the folder is not empty".to_owned(),
                });
            }
        }
        let item = format!("{}/{}", self.config.files_url(), node.id);
        if options.use_trash {
            let url = self.url(&item, &[("supportsAllDrives", "true"), ("fields", "id")])?;
            self.send_json(
                &session,
                reqwest::Method::PATCH,
                url,
                &serde_json::json!({ "trashed": true }),
                &entry.location.uri,
                &cancellation,
            )
            .await?;
            return Ok(());
        }
        let url = self.url(&item, &[("supportsAllDrives", "true")])?;
        let response = send_with_retry(
            || {
                self.http
                    .delete(url.clone())
                    .header(AUTHORIZATION, bearer(&session.token))
            },
            true,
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
        let (session, node) = self.resolve(&entry.location, &cancellation).await?;
        self.download(&session, &node, None, &entry.location.uri, &cancellation)
            .await
    }

    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        let (session, node) = self.resolve(&entry.location, &cancellation).await?;
        if node.export.is_some() {
            // An export is generated on the fly and cannot be read from the middle.
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::RANDOM_ACCESS,
            });
        }
        if length == Some(0) {
            return Ok(Box::pin(tokio::io::empty()));
        }
        self.download(
            &session,
            &node,
            Some((offset, length)),
            &entry.location.uri,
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
            // Drive keeps duplicate names, so the old file is trashed before the new one takes
            // its name; the trash keeps it recoverable.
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
                use_trash: false,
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

impl GoogleDriveFileSystemProvider {
    async fn start_upload(
        &self,
        destination: &Location,
        options: WriteOptions,
        expected_size: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        check(&cancellation)?;
        let (session, _) = self.session(destination).await?;
        let (parent, name) = self
            .parent_and_name(&session, destination, &cancellation)
            .await?;
        if parent.kind != NodeKind::Folder {
            return Err(if parent.is_directory() {
                VfsError::PermissionDenied {
                    location: destination.uri.clone(),
                }
            } else {
                VfsError::NotADirectory {
                    location: destination.uri.clone(),
                }
            });
        }
        let siblings = self
            .children(&session, &parent, &destination.uri, &cancellation)
            .await?;
        let existing = siblings.iter().find(|sibling| sibling.shown_name == name);
        let fields = "id,name,mimeType,size,md5Checksum";
        let (start_method, start_url, metadata) = match existing {
            Some(existing) if existing.kind != NodeKind::File => {
                return Err(VfsError::IsADirectory {
                    location: destination.uri.clone(),
                });
            }
            Some(_) if !options.overwrite => {
                return Err(VfsError::AlreadyExists {
                    location: destination.uri.clone(),
                });
            }
            Some(existing) if existing.export.is_some() => {
                return Err(VfsError::UnsupportedCapability {
                    capability: ProviderCapabilities::WRITE,
                });
            }
            Some(existing) => (
                reqwest::Method::PATCH,
                self.url(
                    &format!("{}/{}", self.config.upload_url(), existing.id),
                    &[
                        ("uploadType", "resumable"),
                        ("supportsAllDrives", "true"),
                        ("fields", fields),
                    ],
                )?,
                serde_json::json!({}),
            ),
            None => (
                reqwest::Method::POST,
                self.url(
                    &self.config.upload_url(),
                    &[
                        ("uploadType", "resumable"),
                        ("supportsAllDrives", "true"),
                        ("fields", fields),
                    ],
                )?,
                serde_json::json!({ "name": name, "parents": [parent.id] }),
            ),
        };
        Ok(upload::spawn(UploadJob {
            http: self.http.clone(),
            config: self.config.clone(),
            token: session.token,
            start_method,
            start_url: start_url.into(),
            metadata,
            expected_size,
            cancellation,
            destination_uri: destination.uri.clone(),
        }))
    }
}

/// Turns listed files into nodes, exporting Google documents and numbering duplicate names.
fn nodes_of(
    files: Vec<DriveFile>,
    preference: ExportPreference,
    parent_id: Option<&str>,
) -> Vec<Node> {
    let entries = files
        .into_iter()
        .map(|file| {
            let export = export_format(&file.mime_type, preference);
            let base = match export {
                Some(format) => exported_name(&file.name, format),
                None => file.name.clone(),
            };
            let kind = if file.is_folder() {
                NodeKind::Folder
            } else {
                NodeKind::File
            };
            let created = file.created_time.clone().unwrap_or_default();
            let node = Node {
                kind,
                id: file.id.clone(),
                shown_name: sanitize(&base),
                parent_id: parent_id
                    .map(str::to_owned)
                    .or_else(|| file.parents.first().cloned()),
                export,
                file: Some(file),
            };
            (node, created)
        })
        .collect();
    name_uniquely(entries)
}

/// Gives each node a name that is unique among its siblings.
fn name_uniquely(entries: Vec<(Node, String)>) -> Vec<Node> {
    let names: Vec<DriveName> = entries
        .iter()
        .map(|(node, created)| DriveName {
            id: node.id.clone(),
            name: node.shown_name.clone(),
            created: created.clone(),
        })
        .collect();
    let shown = disambiguate(&names);
    entries
        .into_iter()
        .zip(shown)
        .map(|((mut node, _), shown)| {
            node.shown_name = shown;
            node
        })
        .collect()
}

/// A Drive name as a path segment: a slash would split it, an empty name would vanish.
fn sanitize(name: &str) -> String {
    if name.is_empty() {
        return "(unnamed)".to_owned();
    }
    name.replace('/', "\u{2215}")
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
