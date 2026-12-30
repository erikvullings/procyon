use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    CONSERVATIVE_POLL_INTERVAL, ChangeTracking, CopyCommitOptions, DirectoryPage, EntryRef,
    FileSystemProvider, ListOptions, ProviderCapabilities, ProviderChangeStream,
    ProviderReadStream, ProviderWriteStream, RemoveOptions, TransferCapabilities, TransferEndpoint,
    VfsError, WriteOptions,
};
use futures::StreamExt;
use reqwest::{Method, StatusCode};
use tokio::sync::RwLock;
use tokio_util::io::{ReaderStream, StreamReader};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::digest::{DigestChallenge, generate_client_nonce};
use crate::nextcloud::{CHUNKED_THRESHOLD, ChunkedUpload, NextcloudLayout, is_nextcloud};
use crate::xml::{parse_checksums, parse_multistatus};

/// How a WebDAV connection authenticates. Mirrors
/// `fm_connections::WebDavAuthenticationScheme` (`fm-vfs-webdav` must not
/// depend on `fm-connections`, matching the SSH/FTP precedent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebDavAuthScheme {
    /// HTTP Basic authentication.
    Basic,
    /// HTTP Digest authentication (RFC 2617/7616, `MD5`/`MD5-sess`, `qop=auth`).
    Digest,
}

/// Resolved connection parameters. The password must never be logged.
#[derive(Clone)]
pub struct WebDavConnectionParameters {
    /// The WebDAV collection's base URL, e.g.
    /// `https://cloud.example.test/remote.php/dav/files/erik`.
    pub base_url: String,
    /// Login name.
    pub username: String,
    /// Login password.
    pub password: String,
    /// Authentication scheme to use.
    pub auth_scheme: WebDavAuthScheme,
}

/// Resolves an opaque connection id to configuration and credentials.
#[async_trait]
pub trait WebDavConnectionResolver: Send + Sync {
    /// Resolve one saved connection.
    async fn resolve(&self, id: &str) -> Result<WebDavConnectionParameters, VfsError>;
}

struct CachedDigest {
    challenge: DigestChallenge,
    nonce_count: AtomicU32,
}

/// VFS provider for WebDAV (RFC 4918) over HTTP(S), supporting Basic and
/// Digest authentication.
///
/// TLS certificate validation is real: this provider issues every request
/// through a plain `reqwest::Client`, whose `rustls` backend (this
/// workspace's default, see `Cargo.toml`) validates certificates against the
/// platform trust store by default and offers no
/// `danger_accept_invalid_certs` opt-in anywhere in this crate.
pub struct WebDavFileSystemProvider {
    resolver: Arc<dyn WebDavConnectionResolver>,
    client: reqwest::Client,
    digest_cache: RwLock<HashMap<String, Arc<CachedDigest>>>,
    range_support: RwLock<HashMap<String, bool>>,
    /// Whether the server behind a connection is a Nextcloud/ownCloud, found once.
    nextcloud: RwLock<HashMap<String, bool>>,
}

struct Parsed {
    connection_id: String,
    segments: Vec<String>,
    uri: String,
}

impl Parsed {
    fn parse(location: &Location) -> Result<Self, VfsError> {
        if location.provider_id.as_str() != "webdav" {
            return Err(invalid(&location.uri));
        }
        let remainder = location
            .uri
            .strip_prefix("webdav://")
            .ok_or_else(|| invalid(&location.uri))?;
        let (connection_id, path) = remainder
            .split_once('/')
            .ok_or_else(|| invalid(&location.uri))?;
        uuid::Uuid::parse_str(connection_id).map_err(|_| invalid(&location.uri))?;
        let segments = if path.is_empty() {
            Vec::new()
        } else {
            path.split('/')
                .map(|segment| percent_decode(segment).ok_or_else(|| invalid(&location.uri)))
                .collect::<Result<Vec<_>, _>>()?
        };
        Ok(Self {
            connection_id: connection_id.to_owned(),
            segments,
            uri: location.uri.clone(),
        })
    }
}

fn percent_decode(segment: &str) -> Option<String> {
    percent_encoding::percent_decode_str(segment)
        .decode_utf8()
        .ok()
        .map(std::borrow::Cow::into_owned)
}

impl WebDavFileSystemProvider {
    /// Creates a provider.
    #[must_use]
    pub fn new(resolver: Arc<dyn WebDavConnectionResolver>) -> Self {
        Self {
            resolver,
            client: reqwest::Client::new(),
            digest_cache: RwLock::new(HashMap::new()),
            range_support: RwLock::new(HashMap::new()),
            nextcloud: RwLock::new(HashMap::new()),
        }
    }

    /// Verifies transport security and login without retaining a session.
    pub async fn verify_connectivity(
        parameters: &WebDavConnectionParameters,
    ) -> Result<(), VfsError> {
        let client = reqwest::Client::new();
        let url = base_url(parameters)?;
        let digest_cache = RwLock::new(HashMap::new());
        let response = execute(
            &client,
            &parameters.base_url,
            parameters,
            &digest_cache,
            propfind_method(),
            url,
            &[("Depth", "0")],
            Some(PROPFIND_BODY.as_bytes().to_vec()),
        )
        .await?;
        if response.status().is_success() || response.status() == StatusCode::MULTI_STATUS {
            Ok(())
        } else {
            Err(map_status(response.status(), "webdav connection"))
        }
    }

    fn url_for(
        &self,
        parsed: &Parsed,
        parameters: &WebDavConnectionParameters,
    ) -> Result<url::Url, VfsError> {
        let mut url = base_url(parameters)?;
        {
            let mut segments = url.path_segments_mut().map_err(|()| invalid(&parsed.uri))?;
            segments.pop_if_empty();
            for segment in &parsed.segments {
                segments.push(segment);
            }
        }
        Ok(url)
    }

    async fn resolve(&self, parsed: &Parsed) -> Result<WebDavConnectionParameters, VfsError> {
        self.resolver.resolve(&parsed.connection_id).await
    }

    async fn request(
        &self,
        parameters: &WebDavConnectionParameters,
        method: Method,
        url: url::Url,
        extra_header: Option<(&str, &str)>,
        body: Option<Vec<u8>>,
    ) -> Result<reqwest::Response, VfsError> {
        execute(
            &self.client,
            &parameters.base_url,
            parameters,
            &self.digest_cache,
            method,
            url,
            extra_header.as_slice(),
            body,
        )
        .await
    }

    /// The Nextcloud layout of a connection whose server really is a Nextcloud/ownCloud
    /// (`status.php` says so; asked once per connection).
    async fn nextcloud_layout(
        &self,
        connection_id: &str,
        parameters: &WebDavConnectionParameters,
    ) -> Option<NextcloudLayout> {
        let layout = NextcloudLayout::from_base_url(&parameters.base_url)?;
        if let Some(known) = self.nextcloud.read().await.get(connection_id) {
            return known.then_some(layout);
        }
        let found = is_nextcloud(&self.client, &layout).await;
        self.nextcloud
            .write()
            .await
            .insert(connection_id.to_owned(), found);
        found.then_some(layout)
    }

    async fn probe_range_support(
        &self,
        connection_id: &str,
        parameters: &WebDavConnectionParameters,
    ) -> bool {
        if let Some(cached) = self.range_support.read().await.get(connection_id) {
            return *cached;
        }
        let Ok(base) = base_url(parameters) else {
            return false;
        };
        let supported = self
            .request(parameters, Method::HEAD, base, None, None)
            .await
            .map(|response| {
                response
                    .headers()
                    .get(reqwest::header::ACCEPT_RANGES)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|value| value.contains("bytes"))
            })
            .unwrap_or(false);
        self.range_support
            .write()
            .await
            .insert(connection_id.to_owned(), supported);
        supported
    }
}

const PROPFIND_BODY: &str =
    r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:allprop/></D:propfind>"#;

const CHECKSUM_PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:" xmlns:oc="http://owncloud.org/ns"><D:prop><oc:checksums/></D:prop></D:propfind>"#;

fn propfind_method() -> Method {
    Method::from_bytes(b"PROPFIND").expect("PROPFIND is a valid HTTP method token")
}
fn proppatch_method() -> Method {
    Method::from_bytes(b"PROPPATCH").expect("PROPPATCH is a valid HTTP method token")
}
fn mkcol_method() -> Method {
    Method::from_bytes(b"MKCOL").expect("MKCOL is a valid HTTP method token")
}
fn move_method() -> Method {
    Method::from_bytes(b"MOVE").expect("MOVE is a valid HTTP method token")
}
fn copy_method() -> Method {
    Method::from_bytes(b"COPY").expect("COPY is a valid HTTP method token")
}

fn base_url(parameters: &WebDavConnectionParameters) -> Result<url::Url, VfsError> {
    url::Url::parse(&parameters.base_url).map_err(|_| VfsError::InvalidLocation {
        location: parameters.base_url.clone(),
    })
}

#[allow(clippy::too_many_arguments)]
async fn execute(
    client: &reqwest::Client,
    cache_key: &str,
    parameters: &WebDavConnectionParameters,
    digest_cache: &RwLock<HashMap<String, Arc<CachedDigest>>>,
    method: Method,
    url: url::Url,
    extra_headers: &[(&str, &str)],
    body: Option<Vec<u8>>,
) -> Result<reqwest::Response, VfsError> {
    let path = url.path().to_owned();
    let build = |body: Option<Vec<u8>>| {
        let mut builder = client.request(method.clone(), url.clone());
        for (name, value) in extra_headers {
            builder = builder.header(*name, *value);
        }
        if let Some(body) = body {
            builder = builder.body(body);
        }
        builder
    };

    match parameters.auth_scheme {
        WebDavAuthScheme::Basic => build(body)
            .basic_auth(&parameters.username, Some(&parameters.password))
            .send()
            .await
            .map_err(map_reqwest),
        WebDavAuthScheme::Digest => {
            let cached = digest_cache.read().await.get(cache_key).cloned();
            if let Some(cached) = cached {
                let nc = cached.nonce_count.fetch_add(1, Ordering::SeqCst) + 1;
                let cnonce = generate_client_nonce();
                let header = cached.challenge.authorization(
                    &parameters.username,
                    &parameters.password,
                    method.as_str(),
                    &path,
                    nc,
                    &cnonce,
                );
                let response = build(body.clone())
                    .header(reqwest::header::AUTHORIZATION, header)
                    .send()
                    .await
                    .map_err(map_reqwest)?;
                if response.status() != StatusCode::UNAUTHORIZED {
                    return Ok(response);
                }
                // Stale or rejected cached nonce: fall through and refresh below.
            }

            let unauthenticated = build(body.clone()).send().await.map_err(map_reqwest)?;
            if unauthenticated.status() != StatusCode::UNAUTHORIZED {
                return Ok(unauthenticated);
            }
            let Some(header) = unauthenticated
                .headers()
                .get(reqwest::header::WWW_AUTHENTICATE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned)
            else {
                return Ok(unauthenticated);
            };
            let challenge = DigestChallenge::parse(&header).map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?;
            let cnonce = generate_client_nonce();
            let auth_header = challenge.authorization(
                &parameters.username,
                &parameters.password,
                method.as_str(),
                &path,
                1,
                &cnonce,
            );
            digest_cache.write().await.insert(
                cache_key.to_owned(),
                Arc::new(CachedDigest {
                    challenge,
                    nonce_count: AtomicU32::new(1),
                }),
            );
            build(body)
                .header(reqwest::header::AUTHORIZATION, auth_header)
                .send()
                .await
                .map_err(map_reqwest)
        }
    }
}

pub(crate) fn map_reqwest(error: reqwest::Error) -> VfsError {
    VfsError::Io {
        message: error.to_string(),
    }
}

pub(crate) fn map_status(status: StatusCode, location: &str) -> VfsError {
    match status {
        StatusCode::PAYLOAD_TOO_LARGE => VfsError::Io {
            message: "the server or a proxy refused a file of this size (413 Payload Too Large)"
                .to_owned(),
        },
        StatusCode::NOT_FOUND => VfsError::NotFound {
            location: location.to_owned(),
        },
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => VfsError::PermissionDenied {
            location: location.to_owned(),
        },
        StatusCode::LOCKED => VfsError::Locked {
            location: location.to_owned(),
        },
        StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT => VfsError::AlreadyExists {
            location: location.to_owned(),
        },
        other => VfsError::Io {
            message: format!("WebDAV request failed with status {other}"),
        },
    }
}

fn cancelled(cancellation: &CancellationToken) -> Result<(), VfsError> {
    if cancellation.is_cancelled() {
        Err(VfsError::Cancelled)
    } else {
        Ok(())
    }
}

fn invalid(location: &str) -> VfsError {
    VfsError::InvalidLocation {
        location: location.to_owned(),
    }
}

fn entry(location: Location) -> EntryRef {
    EntryRef {
        id: entry_id_for(&location),
        location,
    }
}

fn entry_id_for(location: &Location) -> EntryId {
    EntryId::from(Uuid::new_v5(&Uuid::NAMESPACE_URL, location.uri.as_bytes()))
}

fn decoded_path(text: &str) -> String {
    // `href`/URL text may include a scheme+authority or be server-relative;
    // only the path component matters for comparison and name extraction.
    let path = url::Url::parse(text)
        .map(|url| url.path().to_owned())
        .unwrap_or_else(|_| text.to_owned());
    percent_encoding::percent_decode_str(&path)
        .decode_utf8()
        .map(std::borrow::Cow::into_owned)
        .unwrap_or(path)
}

#[async_trait]
impl FileSystemProvider for WebDavFileSystemProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("webdav")
    }

    fn schemes(&self) -> &'static [&'static str] {
        &["webdav"]
    }

    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        fm_vfs::validate_connection_location(location, "webdav", self.schemes(), true)
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::LIST
            | ProviderCapabilities::READ
            | ProviderCapabilities::WRITE
            | ProviderCapabilities::CREATE_DIRECTORY
            | ProviderCapabilities::RENAME
            | ProviderCapabilities::MOVE
            | ProviderCapabilities::SERVER_SIDE_COPY
            | ProviderCapabilities::DELETE
            | ProviderCapabilities::RANDOM_ACCESS
    }

    /// Task 0108. `server_side_copy`/`server_side_move` are `true` — WebDAV's
    /// native `COPY`/`MOVE` methods. `random_read` reflects whether this
    /// connection's server advertised `Accept-Ranges: bytes` the last time it
    /// was probed (never assumed, see [`Self::probe_range_support`]);
    /// `random_write` stays `false` (no provider-side offset-write primitive
    /// is implemented).
    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        let parsed = Parsed::parse(location)?;
        let random_read = self
            .range_support
            .try_read()
            .ok()
            .and_then(|cache| cache.get(&parsed.connection_id).copied())
            .unwrap_or(false);
        Ok(TransferCapabilities {
            endpoint: TransferEndpoint::new(format!("webdav:{}", parsed.connection_id)),
            server_side_copy: true,
            server_side_move: true,
            // A large file on Nextcloud goes up in chunks, which needs the size up front.
            sized_upload: true,
            resumable_download: false,
            random_read,
            random_write: false,
            tuning: fm_vfs::StreamTuning::HTTP_LIKE,
        })
    }

    /// WebDAV has no native change-notification mechanism; `fm-application`'s
    /// directory service polls conservatively instead (task 0109).
    fn change_tracking(&self) -> ChangeTracking {
        ChangeTracking::Poll {
            interval: CONSERVATIVE_POLL_INTERVAL,
        }
    }

    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        cancelled(&cancellation)?;
        if options.page_size == 0 {
            return Err(invalid(&location.uri));
        }
        let parsed = Parsed::parse(location)?;
        let parameters = self.resolve(&parsed).await?;
        self.probe_range_support(&parsed.connection_id, &parameters)
            .await;
        let url = self.url_for(&parsed, &parameters)?;
        let response = self
            .request(
                &parameters,
                propfind_method(),
                url.clone(),
                Some(("Depth", "1")),
                Some(PROPFIND_BODY.as_bytes().to_vec()),
            )
            .await?;
        if !(response.status().is_success() || response.status() == StatusCode::MULTI_STATUS) {
            return Err(map_status(response.status(), &location.uri));
        }
        let body = response.bytes().await.map_err(map_reqwest)?;
        let dav_entries = parse_multistatus(&body).map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
        cancelled(&cancellation)?;

        let self_path = decoded_path(url.as_str());
        let mut summaries = Vec::new();
        for dav_entry in dav_entries {
            let href_path = decoded_path(&dav_entry.href);
            if href_path.trim_end_matches('/') == self_path.trim_end_matches('/') {
                continue; // The collection's own PROPFIND response describes itself.
            }
            let name = href_path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned();
            if name.is_empty() {
                continue;
            }
            let child_location = location.join(&name).map_err(|_| invalid(&location.uri))?;
            summaries.push(EntrySummary {
                id: entry_id_for(&child_location),
                location: child_location,
                name: name.clone(),
                kind: if dav_entry.is_collection {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                },
                size: (!dav_entry.is_collection).then_some(dav_entry.content_length.unwrap_or(0)),
                modified_at: dav_entry.last_modified,
                created_at: None,
                hidden: name.starts_with('.'),
                read_only: false,
                extension: std::path::Path::new(&name)
                    .extension()
                    .and_then(|value| value.to_str())
                    .map(str::to_owned),
                mime_type: None,
                icon_key: None,
                metadata_revision: 0,
                git_status: None,
                availability: None,
                cloud_provider: None,
            });
        }

        let offset = options
            .continuation_token
            .as_deref()
            .unwrap_or("0")
            .parse::<usize>()
            .map_err(|_| invalid(&location.uri))?;
        let total = summaries.len();
        let page: Vec<_> = summaries
            .into_iter()
            .skip(offset)
            .take(options.page_size)
            .collect();
        let next = offset + page.len();
        let has_more = next < total;
        Ok(DirectoryPage {
            entries: page,
            total_known_entries: Some(total as u64),
            has_more,
            continuation_token: has_more.then(|| next.to_string()),
        })
    }

    async fn metadata(
        &self,
        entry_ref: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        Ok(EntryMetadata {
            entry_id: entry_ref.id,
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
        entry_ref: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        let parent = entry_ref
            .location
            .parent()
            .map_err(|_| invalid(&entry_ref.location.uri))?
            .ok_or_else(|| invalid(&entry_ref.location.uri))?;
        let name = entry_ref
            .location
            .name()
            .map_err(|_| invalid(&entry_ref.location.uri))?;
        self.list(&parent, ListOptions::default(), cancellation)
            .await?
            .entries
            .into_iter()
            .find(|candidate| candidate.name == name)
            .ok_or_else(|| VfsError::NotFound {
                location: entry_ref.location.uri.clone(),
            })
    }

    /// One `PROPFIND` of the file itself, rather than a listing of its whole folder.
    async fn identity(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::FileIdentity, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(&entry.location)?;
        let parameters = self.resolve(&parsed).await?;
        let url = self.url_for(&parsed, &parameters)?;
        let response = self
            .request(
                &parameters,
                propfind_method(),
                url,
                Some(("Depth", "0")),
                Some(PROPFIND_BODY.as_bytes().to_vec()),
            )
            .await?;
        if !(response.status().is_success() || response.status() == StatusCode::MULTI_STATUS) {
            return Err(map_status(response.status(), &entry.location.uri));
        }
        let body = response.bytes().await.map_err(map_reqwest)?;
        let found = parse_multistatus(&body)
            .map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?
            .into_iter()
            .next()
            .ok_or_else(|| VfsError::NotFound {
                location: entry.location.uri.clone(),
            })?;
        Ok(fm_vfs::FileIdentity {
            kind: if found.is_collection {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size: (!found.is_collection).then_some(found.content_length.unwrap_or(0)),
            modified_at: found.last_modified,
            revision: found.etag,
        })
    }

    fn native_hash_algorithms(&self) -> &'static [fm_vfs::HashAlgorithm] {
        &[fm_vfs::HashAlgorithm::Sha1, fm_vfs::HashAlgorithm::Md5]
    }

    /// The checksum a Nextcloud/ownCloud server keeps for a file (`oc:checksums`), when it has
    /// one. Other servers, and files uploaded without one, answer `None` (task 0495).
    async fn native_hash(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::NativeHash>, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(file)?;
        let parameters = self.resolve(&parsed).await?;
        let url = self.url_for(&parsed, &parameters)?;
        let response = self
            .request(
                &parameters,
                propfind_method(),
                url,
                Some(("Depth", "0")),
                Some(CHECKSUM_PROPFIND_BODY.as_bytes().to_vec()),
            )
            .await?;
        if !(response.status().is_success() || response.status() == StatusCode::MULTI_STATUS) {
            return Ok(None);
        }
        let body = response.bytes().await.map_err(map_reqwest)?;
        let found = parse_checksums(&body).map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;

        Ok(found.iter().find_map(|(algorithm, hex)| {
            let algorithm = match algorithm.as_str() {
                "SHA1" => fm_vfs::HashAlgorithm::Sha1,
                "MD5" => fm_vfs::HashAlgorithm::Md5,
                _ => return None,
            };
            fm_vfs::decode_hex(hex).map(|value| fm_vfs::NativeHash { algorithm, value })
        }))
    }

    async fn file_size(
        &self,
        entry_ref: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        self.inspect(entry_ref, cancellation)
            .await?
            .size
            .ok_or_else(|| VfsError::IsADirectory {
                location: entry_ref.location.uri.clone(),
            })
    }

    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&cancellation)?;
        let destination = location.join(name).map_err(|_| invalid(&location.uri))?;
        let parsed = Parsed::parse(&destination)?;
        let parameters = self.resolve(&parsed).await?;
        let url = self.url_for(&parsed, &parameters)?;
        let response = self
            .request(&parameters, mkcol_method(), url, None, None)
            .await?;
        if response.status().is_success() {
            Ok(entry(destination))
        } else {
            Err(map_status(response.status(), &destination.uri))
        }
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&cancellation)?;
        let source_parsed = Parsed::parse(&source.location)?;
        let destination_parsed = Parsed::parse(destination)?;
        if source_parsed.connection_id != destination_parsed.connection_id {
            return Err(invalid(&destination.uri));
        }
        let parameters = self.resolve(&source_parsed).await?;
        let source_url = self.url_for(&source_parsed, &parameters)?;
        let destination_url = self.url_for(&destination_parsed, &parameters)?;
        let response = self
            .request(
                &parameters,
                move_method(),
                source_url,
                Some(("Destination", destination_url.as_str())),
                None,
            )
            .await?;
        if response.status().is_success() {
            Ok(entry(destination.clone()))
        } else {
            Err(map_status(response.status(), &destination.uri))
        }
    }

    async fn rename_exclusive(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&cancellation)?;
        let source_parsed = Parsed::parse(&source.location)?;
        let destination_parsed = Parsed::parse(destination)?;
        if source_parsed.connection_id != destination_parsed.connection_id {
            return Err(invalid(&destination.uri));
        }
        let parameters = self.resolve(&source_parsed).await?;
        let source_url = self.url_for(&source_parsed, &parameters)?;
        let destination_url = self.url_for(&destination_parsed, &parameters)?;
        let response = execute(
            &self.client,
            &parameters.base_url,
            &parameters,
            &self.digest_cache,
            move_method(),
            source_url,
            &[
                ("Destination", destination_url.as_str()),
                ("Overwrite", "F"),
            ],
            None,
        )
        .await?;
        if response.status().is_success() {
            Ok(entry(destination.clone()))
        } else {
            Err(map_status(response.status(), &destination.uri))
        }
    }

    async fn remove(
        &self,
        entry_ref: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        cancelled(&cancellation)?;
        if options.use_trash {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::DELETE,
            });
        }
        let parsed = Parsed::parse(&entry_ref.location)?;
        let parameters = self.resolve(&parsed).await?;
        let url = self.url_for(&parsed, &parameters)?;
        let response = self
            .request(&parameters, Method::DELETE, url, None, None)
            .await?;
        if response.status().is_success() || response.status() == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(map_status(response.status(), &entry_ref.location.uri))
        }
    }

    async fn set_modified_time(
        &self,
        entry_ref: &EntryRef,
        modified_unix_seconds: i64,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        cancelled(&cancellation)?;
        let unsupported = || VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::SET_TIMESTAMPS,
        };
        let time =
            chrono::DateTime::from_timestamp(modified_unix_seconds, 0).ok_or_else(unsupported)?;
        let parsed = Parsed::parse(&entry_ref.location)?;
        let parameters = self.resolve(&parsed).await?;
        let url = self.url_for(&parsed, &parameters)?;
        // Nextcloud and ownCloud protect `getlastmodified` and take `lastmodified`, in Unix
        // seconds, instead.
        let (property, value) = if self
            .nextcloud_layout(&parsed.connection_id, &parameters)
            .await
            .is_some()
        {
            ("lastmodified", modified_unix_seconds.to_string())
        } else {
            (
                "getlastmodified",
                time.format("%a, %d %b %Y %H:%M:%S GMT").to_string(),
            )
        };
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><D:propertyupdate xmlns:D="DAV:"><D:set><D:prop><D:{property}>{value}</D:{property}></D:prop></D:set></D:propertyupdate>"#
        );
        let response = self
            .request(
                &parameters,
                proppatch_method(),
                url,
                Some(("Content-Type", "application/xml; charset=utf-8")),
                Some(body.into_bytes()),
            )
            .await?;
        let status = response.status();
        if status == StatusCode::MULTI_STATUS {
            // The request is answered per property: a server that protects the property says so
            // here and the copy keeps the time the destination gave it.
            let text = response.text().await.unwrap_or_default();
            return if text.contains(" 200 ") {
                Ok(())
            } else {
                Err(unsupported())
            };
        }
        if status.is_success() {
            Ok(())
        } else if matches!(status.as_u16(), 403 | 405 | 409 | 501) {
            Err(unsupported())
        } else {
            Err(map_status(status, &entry_ref.location.uri))
        }
    }

    async fn open_read(
        &self,
        entry_ref: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(&entry_ref.location)?;
        let parameters = self.resolve(&parsed).await?;
        let url = self.url_for(&parsed, &parameters)?;
        let response = self
            .request(&parameters, Method::GET, url, None, None)
            .await?;
        if !response.status().is_success() {
            return Err(map_status(response.status(), &entry_ref.location.uri));
        }
        let stream = response
            .bytes_stream()
            .map(|chunk| chunk.map_err(std::io::Error::other));
        Ok(Box::pin(StreamReader::new(stream)))
    }

    /// A ranged `GET` (task 0316). A server that ignores `Range` answers `200` with the whole
    /// body; the offset is then skipped here, so the caller always gets the bytes it asked for.
    /// `random_read` in [`Self::transfer_capabilities`] still only reflects `Accept-Ranges`, so
    /// planners do not choose a ranged read the server cannot serve cheaply.
    async fn read_range(
        &self,
        entry_ref: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        use tokio::io::AsyncReadExt;

        cancelled(&cancellation)?;
        let parsed = Parsed::parse(&entry_ref.location)?;
        let parameters = self.resolve(&parsed).await?;
        let url = self.url_for(&parsed, &parameters)?;
        let range = match length {
            Some(length) if length > 0 => format!("bytes={offset}-{}", offset + length - 1),
            Some(_) => format!("bytes={offset}-{offset}"),
            None => format!("bytes={offset}-"),
        };
        let response = self
            .request(&parameters, Method::GET, url, Some(("Range", &range)), None)
            .await?;
        let status = response.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            // The offset is at or past the end: there is nothing to read.
            return Ok(Box::pin(tokio::io::empty()));
        }
        if !status.is_success() {
            return Err(map_status(status, &entry_ref.location.uri));
        }
        let mut reader: ProviderReadStream = Box::pin(StreamReader::new(
            response
                .bytes_stream()
                .map(|chunk| chunk.map_err(std::io::Error::other)),
        ));
        if status != StatusCode::PARTIAL_CONTENT && offset > 0 {
            let mut skipped = (&mut reader).take(offset);
            tokio::io::copy(&mut skipped, &mut tokio::io::sink())
                .await
                .map_err(|error| VfsError::Io {
                    message: error.to_string(),
                })?;
        }
        Ok(match length {
            Some(length) => Box::pin(reader.take(length)),
            None => reader,
        })
    }

    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        cancelled(&cancellation)?;
        if !options.overwrite
            && self
                .inspect(&entry(destination.clone()), CancellationToken::new())
                .await
                .is_ok()
        {
            return Err(VfsError::AlreadyExists {
                location: destination.uri.clone(),
            });
        }
        let parsed = Parsed::parse(destination)?;
        let parameters = self.resolve(&parsed).await?;
        let url = self.url_for(&parsed, &parameters)?;
        // A cached Digest challenge must exist before the streaming body
        // starts: a mid-stream 401 cannot be safely replayed against a
        // one-shot reader, so Digest connections are primed with a cheap
        // `HEAD` request first (documented limitation, see the crate-level
        // module doc).
        if parameters.auth_scheme == WebDavAuthScheme::Digest {
            let _ = self
                .request(&parameters, Method::HEAD, url.clone(), None, None)
                .await;
        }
        let request_path = url.path().to_owned();
        let cached_digest = self
            .digest_cache
            .read()
            .await
            .get(&parameters.base_url)
            .cloned();
        let client = self.client.clone();
        let (writer, reader, completion) = fm_vfs::upload_pipe(65536);
        let destination_uri = destination.uri.clone();
        tokio::spawn(async move {
            let body = reqwest::Body::wrap_stream(ReaderStream::new(reader));
            let mut builder = client.request(Method::PUT, url);
            // Nextcloud and ownCloud take the file's time with the upload and refuse to change
            // it afterwards through `getlastmodified`; other servers ignore the header.
            if let Some(modified) = options.modified_unix_seconds {
                builder = builder.header("X-OC-Mtime", modified);
            }
            match parameters.auth_scheme {
                WebDavAuthScheme::Basic => {
                    builder = builder.basic_auth(&parameters.username, Some(&parameters.password));
                }
                WebDavAuthScheme::Digest => {
                    if let Some(cached) = cached_digest {
                        let nc = cached.nonce_count.fetch_add(1, Ordering::SeqCst) + 1;
                        let cnonce = generate_client_nonce();
                        let header = cached.challenge.authorization(
                            &parameters.username,
                            &parameters.password,
                            "PUT",
                            &request_path,
                            nc,
                            &cnonce,
                        );
                        builder = builder.header(reqwest::header::AUTHORIZATION, header);
                    }
                }
            }
            // `shutdown` waits for this verdict: a server that refuses the PUT fails the copy
            // here, and the temporary is only published once the server has finished it.
            let verdict = match builder.body(body).send().await {
                Ok(response) if response.status().is_success() => Ok(()),
                Ok(response) => Err(map_status(response.status(), &destination_uri)),
                Err(error) => Err(VfsError::Io {
                    message: error.to_string(),
                }),
            };
            completion.finish(verdict);
        });
        Ok(writer)
    }

    /// Large files on a Nextcloud/ownCloud go up in chunks (task 0508), so no request is bigger
    /// than a proxy's body limit and a lost chunk is sent again alone. Every other server, and
    /// every smaller file, keeps the single streaming `PUT`.
    async fn open_write_sized(
        &self,
        destination: &Location,
        options: WriteOptions,
        expected_size: u64,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        if expected_size < CHUNKED_THRESHOLD {
            return self.open_write(destination, options, cancellation).await;
        }
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(destination)?;
        let parameters = self.resolve(&parsed).await?;
        // Chunks are sent from a spawned task, which cannot replay a Digest challenge.
        if parameters.auth_scheme != WebDavAuthScheme::Basic {
            return self.open_write(destination, options, cancellation).await;
        }
        let Some(layout) = self
            .nextcloud_layout(&parsed.connection_id, &parameters)
            .await
        else {
            return self.open_write(destination, options, cancellation).await;
        };
        if !options.overwrite
            && self
                .inspect(&entry(destination.clone()), CancellationToken::new())
                .await
                .is_ok()
        {
            return Err(VfsError::AlreadyExists {
                location: destination.uri.clone(),
            });
        }
        let url = self.url_for(&parsed, &parameters)?;
        let client = self.client.clone();
        let (writer, reader, completion) = fm_vfs::upload_pipe(65536);
        let uri = destination.uri.clone();
        tokio::spawn(async move {
            let verdict = ChunkedUpload {
                client: &client,
                parameters: &parameters,
                layout: &layout,
                destination: url,
                destination_uri: &uri,
                total: expected_size,
                modified_unix_seconds: options.modified_unix_seconds,
                cancellation: &cancellation,
            }
            .run(reader)
            .await;
            completion.finish(verdict);
        });
        Ok(writer)
    }

    async fn server_side_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        cancelled(&cancellation)?;
        let source_parsed = Parsed::parse(&source.location)?;
        let temporary_parsed = Parsed::parse(temporary)?;
        if source_parsed.connection_id != temporary_parsed.connection_id {
            return Ok(false);
        }
        let parameters = self.resolve(&source_parsed).await?;
        let source_url = self.url_for(&source_parsed, &parameters)?;
        let temporary_url = self.url_for(&temporary_parsed, &parameters)?;
        let response = self
            .request(
                &parameters,
                copy_method(),
                source_url,
                Some(("Destination", temporary_url.as_str())),
                None,
            )
            .await?;
        if response.status().is_success() {
            Ok(true)
        } else {
            Err(map_status(response.status(), &temporary.uri))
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
        if !options.overwrite
            && self
                .inspect(&entry(destination.clone()), CancellationToken::new())
                .await
                .is_ok()
        {
            return Err(VfsError::AlreadyExists {
                location: destination.uri.clone(),
            });
        }
        let temporary = entry(temporary.clone());
        if options.overwrite {
            self.rename(&temporary, destination, cancellation).await
        } else {
            // The check above can be overtaken: the server has to refuse as well.
            self.rename_exclusive(&temporary, destination, cancellation)
                .await
        }
    }

    /// Discarding a temporary that was never created must succeed (matches
    /// the local/SFTP/FTP providers, see task 0108's identical note there).
    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        match self
            .remove(
                &entry(temporary.clone()),
                RemoveOptions::default(),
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
        let a = Parsed::parse(&source.location)?;
        let b = Parsed::parse(destination_directory)?;
        Ok(a.connection_id == b.connection_id)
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
}
