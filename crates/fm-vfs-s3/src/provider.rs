use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use fm_domain::{EntryId, EntryKind, EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    CONSERVATIVE_POLL_INTERVAL, ChangeTracking, CopyCommitOptions, DirectoryPage, EntryRef,
    FileSystemProvider, ListOptions, ProviderCapabilities, ProviderChangeStream,
    ProviderReadStream, ProviderWriteStream, RemoveOptions, TransferCapabilities, TransferEndpoint,
    VfsError, WriteOptions,
};
use futures::TryStreamExt;
use rusty_s3::actions::{
    CreateMultipartUpload, DeleteObject, GetObject, ListObjectsV2, ListParts, PutObject,
};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use tokio_util::io::StreamReader;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::resolver::{S3ConnectionParameters, S3ConnectionResolver};

/// Provider id used by every `s3://` [`Location`].
const S3_PROVIDER: &str = "s3";

/// Default byte threshold above which [`S3FileSystemProvider::open_write`]
/// switches from a single `PutObject` to a multipart upload.
///
/// Kept well under S3's 5 GiB single-`PUT` limit so an upload of unknown
/// total length never risks buffering the whole file in memory: once this
/// many bytes have arrived without seeing end-of-stream, the buffered prefix
/// becomes multipart part 1 and every later chunk streams straight through
/// as its own part instead of accumulating further.
pub const DEFAULT_MULTIPART_THRESHOLD: u64 = 64 * 1024 * 1024;

/// S3's own minimum size for every multipart part except the last one (AWS
/// API reference: `UploadPart`). The buffered prefix that becomes part 1
/// once the threshold is reached is never the last part by construction (a
/// full buffer means more data is still coming), so the threshold itself
/// must never be set below this - a real S3-compatible endpoint rejects a
/// smaller non-final part with `EntityTooSmall` (caught by this crate's real
/// endpoint smoke test against local MinIO; the in-process mock fixture does
/// not enforce this, having no reason to invent a limit its own tests don't
/// need). [`S3FileSystemProvider::with_multipart_threshold`] clamps to this.
const MINIMUM_MULTIPART_PART_SIZE: u64 = 5 * 1024 * 1024;

/// Maximum attempts for each part before the multipart upload is aborted.
const MAX_UPLOAD_PART_ATTEMPTS: usize = 3;

/// Name prefix of the private temporaries the operation engine writes before publishing a copy.
/// Only these are resumable: their multipart upload is left in place when it is interrupted.
const PRIVATE_TEMPORARY_PREFIX: &str = ".fm-copy-";

/// Suffix of the marker object that names the multipart upload in progress for a private
/// temporary (task 0315). An unfinished multipart upload is invisible in object listings, so
/// without this marker a restarted process could not find the upload id again.
const UPLOAD_MARKER_SUFFIX: &str = ".fm-upload";

/// Largest range one `UploadPartCopy` request may copy (S3 allows 5 GiB; stay well below it).
const MAX_COPY_PART_SIZE: u64 = 4 * 1024 * 1024 * 1024;

/// Largest object one `CopyObject` request copies; a larger one is copied in parts.
const SINGLE_COPY_LIMIT: u64 = 5 * 1024 * 1024 * 1024;

/// Pages of 1000 objects one `folder_size` call reads before giving up (200 000 objects).
const FOLDER_SIZE_MAX_PAGES: usize = 200;

/// Duration a presigned request stays valid for. Requests are signed and
/// sent immediately, so this only needs to comfortably exceed one round trip.
const SIGNED_URL_TTL: std::time::Duration = std::time::Duration::from_secs(300);

/// Longest a share link can be valid (the Signature V4 limit).
const MAX_SHARE_LIFETIME: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// How far ahead of this clock the caller's may be when it asks for the longest link.
const CLOCK_SLACK: std::time::Duration = std::time::Duration::from_secs(300);

/// VFS provider for S3-compatible object storage (task 0146): AWS S3 and any
/// endpoint speaking the same API (MinIO, Cloudflare R2, Backblaze B2, ...).
///
/// Buckets have no real directories. `mkdir` therefore creates a zero-byte
/// marker object whose key ends in `/`, matching the convention used by the
/// AWS console and most other S3 clients (documented choice, task 0146's
/// implementation notes: "decide and document" rather than silently no-op).
/// A "directory" is otherwise recognized purely by `ListObjectsV2`'s
/// delimiter/prefix semantics - there is no other server-side concept of one.
pub struct S3FileSystemProvider {
    resolver: Arc<dyn S3ConnectionResolver>,
    http: reqwest::Client,
    multipart_threshold: u64,
    /// Objects above this are copied in parts.
    single_copy_limit: u64,
}

impl S3FileSystemProvider {
    /// Creates a provider using [`DEFAULT_MULTIPART_THRESHOLD`].
    #[must_use]
    pub fn new(resolver: Arc<dyn S3ConnectionResolver>) -> Self {
        Self::with_multipart_threshold(resolver, DEFAULT_MULTIPART_THRESHOLD)
    }

    /// Creates a provider with an explicit multipart threshold, for example
    /// in tests that want to exercise the multipart path without a huge
    /// payload. Clamped up to [`MINIMUM_MULTIPART_PART_SIZE`] - a smaller
    /// value would make the first (non-final) part too small for a real
    /// S3-compatible endpoint to accept.
    #[must_use]
    pub fn with_multipart_threshold(
        resolver: Arc<dyn S3ConnectionResolver>,
        multipart_threshold: u64,
    ) -> Self {
        Self {
            resolver,
            http: reqwest::Client::new(),
            multipart_threshold: multipart_threshold.max(MINIMUM_MULTIPART_PART_SIZE),
            single_copy_limit: SINGLE_COPY_LIMIT,
        }
    }

    /// Lowers the size above which a server-side copy is made in parts of at most that size, so
    /// a test can exercise it without a 5 GiB object.
    #[must_use]
    pub fn with_single_copy_limit(mut self, limit: u64) -> Self {
        self.single_copy_limit = limit.clamp(1, SINGLE_COPY_LIMIT);
        self
    }

    /// Verifies the bucket is reachable and the credentials are accepted,
    /// using a `HeadBucket` request, without retaining a session.
    pub async fn verify_connectivity(params: &S3ConnectionParameters) -> Result<(), VfsError> {
        let bucket = build_bucket(params)?;
        let credentials = Credentials::new(
            params.access_key_id.clone(),
            params.secret_access_key.clone(),
        );
        let action = bucket.head_bucket(Some(&credentials));
        let url = action.sign(SIGNED_URL_TTL);
        let response = reqwest::Client::new()
            .head(url)
            .send()
            .await
            .map_err(map_reqwest)?;
        ensure_success(response).await?;
        Ok(())
    }

    async fn bucket_and_credentials(
        &self,
        connection_id: &str,
    ) -> Result<(Bucket, Credentials), VfsError> {
        let params = self.resolver.resolve(connection_id).await?;
        let bucket = build_bucket(&params)?;
        let credentials = Credentials::new(params.access_key_id, params.secret_access_key);
        Ok((bucket, credentials))
    }
}

impl S3FileSystemProvider {
    /// Starts the background upload behind a writer; `resume_from` continues a sealed partial.
    async fn spawn_upload(
        &self,
        parsed: &Parsed,
        resume_from: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let http = self.http.clone();
        let key = parsed.key.clone();
        let threshold = self.multipart_threshold;
        let (writer, mut reader, completion) = fm_vfs::upload_pipe(64 * 1024);
        tokio::spawn(async move {
            let client = ReqwestMultipartUploadClient {
                http: &http,
                bucket: &bucket,
                credentials: &credentials,
                key: &key,
                resumable: is_private_temporary(&key),
            };
            let upload = tokio::select! {
                result = async {
                    match resume_from {
                        Some(prefix) => resume_upload(&client, prefix, &mut reader).await,
                        None => drive_upload(&client, threshold, &mut reader).await,
                    }
                } => result,
                () = cancellation.cancelled() => Err(VfsError::Cancelled),
            };
            // The writer's `shutdown` waits for this verdict, so a refused or failed upload
            // fails the copy instead of being noticed only when the temporary is published.
            completion.finish(upload);
        });
        Ok(writer)
    }

    /// Turns the multipart upload an interrupted run left for a private temporary into a
    /// regular object holding the parts that were committed (task 0315), so the engine can read
    /// the partial back, prove it against the source and continue after it.
    ///
    /// Every part this provider writes except the last is at least 5 MiB, so any contiguous run
    /// of parts from 1 is a valid object. A missing marker means there is nothing to seal; an
    /// upload that no longer exists just loses its marker. Must not run while a writer for the
    /// same temporary is still uploading.
    async fn seal_partial(&self, parsed: &Parsed) -> Result<(), VfsError> {
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let marker = marker_key(&parsed.key);
        let response = self
            .http
            .get(GetObject::new(&bucket, Some(&credentials), &marker).sign(SIGNED_URL_TTL))
            .send()
            .await
            .map_err(map_reqwest)?;
        let upload_id = match ensure_success(response).await {
            Ok(response) => response.text().await.map_err(map_reqwest)?,
            Err(VfsError::NotFound { .. }) => return Ok(()),
            Err(error) => return Err(error),
        };
        let upload_id = upload_id.trim();
        let client = ReqwestMultipartUploadClient {
            http: &self.http,
            bucket: &bucket,
            credentials: &credentials,
            key: &parsed.key,
            resumable: true,
        };
        let etags = match self
            .committed_parts(&bucket, &credentials, &parsed.key, upload_id)
            .await
        {
            Ok(etags) => etags,
            Err(VfsError::NotFound { .. }) => {
                // The upload expired or was aborted: only the marker is left.
                client.forget_upload().await;
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if etags.is_empty() {
            let _ = client.abort_multipart_upload(upload_id).await;
        } else {
            client.complete_multipart_upload(upload_id, &etags).await?;
        }
        client.forget_upload().await;
        Ok(())
    }

    /// Aborts the multipart upload recorded for a private temporary, so a discarded partial does
    /// not keep costing storage, and removes its marker. Best effort: failures are logged.
    async fn abandon_upload(&self, temporary: &Location) {
        let Ok(parsed) = Parsed::parse(temporary) else {
            return;
        };
        if !is_private_temporary(&parsed.key) {
            return;
        }
        let Ok((bucket, credentials)) = self.bucket_and_credentials(&parsed.connection_id).await
        else {
            return;
        };
        let marker = marker_key(&parsed.key);
        let upload_id = match self
            .http
            .get(GetObject::new(&bucket, Some(&credentials), &marker).sign(SIGNED_URL_TTL))
            .send()
            .await
        {
            Ok(response) => match ensure_success(response).await {
                Ok(response) => response.text().await.unwrap_or_default(),
                Err(_) => return,
            },
            Err(_) => return,
        };
        let client = ReqwestMultipartUploadClient {
            http: &self.http,
            bucket: &bucket,
            credentials: &credentials,
            key: &parsed.key,
            resumable: true,
        };
        if let Err(error) = client.abort_multipart_upload(upload_id.trim()).await
            && !matches!(error, VfsError::NotFound { .. })
        {
            tracing::warn!(%error, "an abandoned multipart upload could not be aborted");
        }
        client.forget_upload().await;
    }

    /// ETags of the contiguous parts `1..=n` committed for `upload_id`.
    async fn committed_parts(
        &self,
        bucket: &Bucket,
        credentials: &Credentials,
        key: &str,
        upload_id: &str,
    ) -> Result<Vec<String>, VfsError> {
        let mut etags: Vec<String> = Vec::new();
        let mut marker = 0_u16;
        loop {
            let mut action = ListParts::new(bucket, Some(credentials), key, upload_id);
            if marker > 0 {
                action.set_part_number_marker(marker);
            }
            let response = self
                .http
                .get(action.sign(SIGNED_URL_TTL))
                .send()
                .await
                .map_err(map_reqwest)?;
            let body = ensure_success(response)
                .await?
                .text()
                .await
                .map_err(map_reqwest)?;
            let page = ListParts::parse_response(&body).map_err(|error| VfsError::Io {
                message: format!("invalid ListParts response: {error}"),
            })?;
            let received = page.parts.len();
            for part in page.parts {
                if usize::from(part.number) != etags.len() + 1 {
                    return Ok(etags);
                }
                marker = part.number;
                etags.push(part.etag);
            }
            if received == 0 || received < usize::from(page.max_parts) {
                return Ok(etags);
            }
        }
    }
}

impl S3FileSystemProvider {
    /// The `x-amz-meta-mtime` of an object, in Unix seconds, when it has one (task 0494).
    async fn stored_mtime(&self, location: &Location) -> Result<Option<i64>, VfsError> {
        let parsed = Parsed::parse(location)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let url = rusty_s3::actions::HeadObject::new(&bucket, Some(&credentials), &parsed.key)
            .sign(SIGNED_URL_TTL);
        let response =
            ensure_success(self.http.head(url).send().await.map_err(map_reqwest)?).await?;
        Ok(response
            .headers()
            .get("x-amz-meta-mtime")
            .and_then(|value| value.to_str().ok())
            .and_then(|text| text.trim().parse().ok()))
    }
}

fn build_bucket(params: &S3ConnectionParameters) -> Result<Bucket, VfsError> {
    let endpoint_text = params
        .endpoint
        .clone()
        .unwrap_or_else(|| format!("https://s3.{}.amazonaws.com", params.region));
    let endpoint: reqwest::Url = endpoint_text.parse().map_err(|_| VfsError::Io {
        message: format!("invalid S3 endpoint URL: {endpoint_text}"),
    })?;
    // Path-style addressing works uniformly against AWS S3 and every
    // S3-compatible endpoint (MinIO, R2, B2); virtual-host style requires a
    // bucket-specific DNS entry that self-hosted endpoints rarely have.
    Bucket::new(
        endpoint,
        UrlStyle::Path,
        params.bucket.clone(),
        params.region.clone(),
    )
    .map_err(|error| VfsError::Io {
        message: format!("invalid S3 bucket configuration: {error}"),
    })
}

#[async_trait]
impl FileSystemProvider for S3FileSystemProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(S3_PROVIDER)
    }

    fn schemes(&self) -> &'static [&'static str] {
        &["s3"]
    }

    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        fm_vfs::validate_connection_location(location, S3_PROVIDER, self.schemes(), true)
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::LIST
            | ProviderCapabilities::READ
            | ProviderCapabilities::WRITE
            | ProviderCapabilities::CREATE_DIRECTORY
            | ProviderCapabilities::RENAME
            | ProviderCapabilities::MOVE
            | ProviderCapabilities::DELETE
            | ProviderCapabilities::SERVER_SIDE_COPY
            | ProviderCapabilities::RANDOM_ACCESS
            | ProviderCapabilities::SET_TIMESTAMPS
    }

    /// Task 0108. The endpoint identifies the concrete connection, which
    /// maps one-to-one onto one bucket in one region - so "same endpoint"
    /// and "same bucket/region" are the same condition here.
    ///
    /// `server_side_move` is `false`: S3 has no native rename, only
    /// `CopyObject` + `DeleteObject` (task 0146's acceptance criteria call
    /// this out explicitly, so the planner never expects an atomic
    /// same-backend move). `server_side_copy` is `true`: `CopyObject` is a
    /// real, implemented fast path within one bucket. `random_read` is
    /// `true` (ranged `GetObject`, see [`Self::read_range`]).
    /// `sized_upload` and `random_write` are `true` for private
    /// temporaries (task 0315): an interrupted multipart upload is sealed and
    /// continued with `UploadPartCopy`, see [`Self::open_write_at`].
    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        let parsed = Parsed::parse(location)?;
        Ok(TransferCapabilities {
            endpoint: TransferEndpoint::new(format!("s3:{}", parsed.connection_id)),
            server_side_copy: true,
            server_side_move: false,
            sized_upload: true,
            resumable_download: false,
            random_read: true,
            random_write: true,
            tuning: fm_vfs::StreamTuning::S3,
        })
    }

    /// S3 has no native change-notification mechanism; `fm-application`'s
    /// directory service polls `list` conservatively instead (task 0109).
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
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;

        let prefix = parsed.list_prefix();
        let mut action = bucket.list_objects_v2(Some(&credentials));
        action.with_delimiter("/");
        if !prefix.is_empty() {
            action.with_prefix(prefix.clone());
        }
        action.with_max_keys(options.page_size);
        if let Some(token) = &options.continuation_token {
            action.with_continuation_token(token.clone());
        }

        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.get(url).send().await.map_err(map_reqwest)?;
        let response = ensure_success(response).await?;
        let body = response.text().await.map_err(map_reqwest)?;
        let parsed_response =
            ListObjectsV2::parse_response(&body).map_err(|error| VfsError::Io {
                message: format!("invalid ListObjectsV2 response: {error}"),
            })?;
        cancelled(&cancellation)?;

        let mut entries = Vec::new();
        for common_prefix in &parsed_response.common_prefixes {
            let Some(name) = directory_name(&common_prefix.prefix, &prefix) else {
                continue;
            };
            let child = location.join(&name).map_err(|_| invalid(&location.uri))?;
            entries.push(directory_summary(child, &name));
        }
        for object in &parsed_response.contents {
            // The zero-byte marker object representing this directory itself
            // is not one of its own children.
            if object.key == prefix {
                continue;
            }
            let Some(name) = object.key.strip_prefix(&prefix) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            let child = location.join(name).map_err(|_| invalid(&location.uri))?;
            let (Some(size), Some(last_modified)) = (object.size, object.last_modified.as_deref())
            else {
                return Err(invalid(&location.uri));
            };
            entries.push(file_summary(child, name, size, last_modified));
        }

        let has_more = parsed_response.next_continuation_token.is_some();
        Ok(DirectoryPage {
            entries,
            total_known_entries: None,
            has_more,
            continuation_token: parsed_response.next_continuation_token,
        })
    }

    /// One listing without a delimiter returns every key below the prefix, so a recursive search
    /// costs a request per page instead of one per folder (task 0523).
    async fn list_flat(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<Option<DirectoryPage>, VfsError> {
        cancelled(&cancellation)?;
        if options.page_size == 0 {
            return Err(invalid(&location.uri));
        }
        let parsed = Parsed::parse(location)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;

        let prefix = parsed.list_prefix();
        let mut action = bucket.list_objects_v2(Some(&credentials));
        if !prefix.is_empty() {
            action.with_prefix(prefix.clone());
        }
        action.with_max_keys(options.page_size);
        if let Some(token) = &options.continuation_token {
            action.with_continuation_token(token.clone());
        }
        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.get(url).send().await.map_err(map_reqwest)?;
        let response = ensure_success(response).await?;
        let body = response.text().await.map_err(map_reqwest)?;
        let parsed_response =
            ListObjectsV2::parse_response(&body).map_err(|error| VfsError::Io {
                message: format!("invalid ListObjectsV2 response: {error}"),
            })?;
        cancelled(&cancellation)?;

        let mut entries = Vec::new();
        for object in &parsed_response.contents {
            let Some(relative) = object.key.strip_prefix(&prefix) else {
                continue;
            };
            // Directory markers (`folder/`) are not files.
            if relative.is_empty() || relative.ends_with('/') {
                continue;
            }
            let mut child = location.clone();
            for segment in relative.split('/') {
                child = child.join(segment).map_err(|_| invalid(&location.uri))?;
            }
            let name = relative.rsplit('/').next().unwrap_or(relative);
            let (Some(size), Some(last_modified)) = (object.size, object.last_modified.as_deref())
            else {
                return Err(invalid(&location.uri));
            };
            entries.push(file_summary(child, name, size, last_modified));
        }
        Ok(Some(DirectoryPage {
            entries,
            total_known_entries: None,
            has_more: parsed_response.next_continuation_token.is_some(),
            continuation_token: parsed_response.next_continuation_token,
        }))
    }

    /// Sums the sizes of every object below the prefix with flat listings (task 0516): a
    /// request per 1000 objects instead of one per folder. A prefix of more than
    /// [`FOLDER_SIZE_MAX_PAGES`] pages returns `None`, and the caller walks it with its own
    /// budget instead of this call running for minutes.
    async fn folder_size(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<u64>, VfsError> {
        let mut total = 0_u64;
        let mut token = None;
        for _ in 0..FOLDER_SIZE_MAX_PAGES {
            let Some(page) = self
                .list_flat(
                    location,
                    ListOptions {
                        page_size: 1000,
                        continuation_token: token.take(),
                    },
                    cancellation.clone(),
                )
                .await?
            else {
                return Ok(None);
            };
            total = page
                .entries
                .iter()
                .filter_map(|entry| entry.size)
                .fold(total, u64::saturating_add);
            if !page.has_more {
                return Ok(Some(total));
            }
            token = page.continuation_token;
        }
        Ok(None)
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
        if let Ok(parsed) = Parsed::parse(&entry.location)
            && is_private_temporary(&parsed.key)
        {
            // A temporary an interrupted run left half-uploaded is only visible once sealed.
            self.seal_partial(&parsed).await?;
        }
        let parent = entry
            .location
            .parent()
            .map_err(|_| invalid(&entry.location.uri))?
            .ok_or_else(|| invalid(&entry.location.uri))?;
        let name = entry
            .location
            .name()
            .map_err(|_| invalid(&entry.location.uri))?;
        let mut summary = self
            .list(&parent, ListOptions::default(), cancellation.clone())
            .await?
            .entries
            .into_iter()
            .find(|found| found.name == name)
            .ok_or_else(|| VfsError::NotFound {
                location: entry.location.uri.clone(),
            })?;
        // A listing only knows when the object was uploaded; the date a copy kept travels as
        // user metadata, which only a HEAD returns (task 0494).
        if summary.kind == EntryKind::File
            && let Ok(Some(seconds)) = self.stored_mtime(&entry.location).await
            && let Some(time) = chrono::DateTime::from_timestamp(seconds, 0)
        {
            summary.modified_at = Some(time);
        }
        Ok(summary)
    }

    /// Stores `modified_unix_seconds` as the object's `x-amz-meta-mtime` (the convention rclone
    /// uses), by copying the object onto itself with replaced metadata. S3 cannot change
    /// metadata in place, and a single copy is limited to 5 GiB, so a larger object keeps its
    /// upload time. Other user metadata of the object is replaced too: Procyon writes none.
    async fn set_modified_time(
        &self,
        entry: &EntryRef,
        modified_unix_seconds: i64,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        const SINGLE_COPY_LIMIT: u64 = 5 * 1024 * 1024 * 1024;
        cancelled(&cancellation)?;
        let size = self.file_size(entry, cancellation.clone()).await?;
        if size > SINGLE_COPY_LIMIT {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::SET_TIMESTAMPS,
            });
        }
        let parsed = Parsed::parse(&entry.location)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let mut action = PutObject::new(&bucket, Some(&credentials), &parsed.key);
        let copy_source = format!("/{}/{}", bucket.name(), encode_copy_source(&parsed.key));
        let mtime = modified_unix_seconds.to_string();
        let headers = [
            ("x-amz-copy-source", copy_source),
            ("x-amz-metadata-directive", "REPLACE".to_owned()),
            ("x-amz-meta-mtime", mtime),
        ];
        for (name, value) in &headers {
            action.headers_mut().insert(*name, value.clone());
        }
        let mut request = self.http.put(action.sign(SIGNED_URL_TTL)).body(Vec::new());
        for (name, value) in headers {
            request = request.header(name, value);
        }
        ensure_success(request.send().await.map_err(map_reqwest)?).await?;
        Ok(())
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        self.inspect(entry, cancellation)
            .await?
            .size
            .ok_or_else(|| VfsError::IsADirectory {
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
        let directory = location.join(name).map_err(|_| invalid(&location.uri))?;
        let parsed = Parsed::parse(&directory)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let marker_key = format!("{}/", parsed.key);
        let action = bucket.put_object(Some(&credentials), &marker_key);
        let url = action.sign(SIGNED_URL_TTL);
        let response = self
            .http
            .put(url)
            .body(Vec::new())
            .send()
            .await
            .map_err(map_reqwest)?;
        ensure_success(response).await?;
        Ok(entry_ref(directory))
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        cancelled(&cancellation)?;
        let from = Parsed::parse(&source.location)?;
        let to = Parsed::parse(destination)?;
        if from.connection_id != to.connection_id {
            return Err(invalid(&destination.uri));
        }
        let (bucket, credentials) = self.bucket_and_credentials(&from.connection_id).await?;
        self.copy_key(&bucket, &credentials, &from.key, None, &to.key)
            .await?;
        delete_object(&self.http, &bucket, &credentials, &from.key).await?;
        Ok(entry_ref(destination.clone()))
    }

    /// `DeleteObject` is idempotent on real S3 - it returns success whether
    /// or not the key existed, and never reports which. That means a target
    /// can be a file (`key`), a directory marker (`key/`), or both never
    /// having existed at all, and this provider cannot tell those apart
    /// before deleting. Both candidate keys are therefore always deleted
    /// unconditionally rather than trying one and inspecting the result.
    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        cancelled(&cancellation)?;
        if options.use_trash {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::DELETE,
            });
        }
        let parsed = Parsed::parse(&entry.location)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;

        if options.recursive {
            let child_prefix = format!("{}/", parsed.key);
            let keys = list_all_keys(&self.http, &bucket, &credentials, &child_prefix).await?;
            for key in keys {
                delete_object_ignoring_not_found(&self.http, &bucket, &credentials, &key).await?;
            }
        }
        delete_object_ignoring_not_found(&self.http, &bucket, &credentials, &parsed.key).await?;
        delete_object_ignoring_not_found(
            &self.http,
            &bucket,
            &credentials,
            &format!("{}/", parsed.key),
        )
        .await
    }

    async fn list_versions(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<Vec<fm_vfs::FileVersion>>, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(file)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let versions = crate::versions::list(
            &self.http,
            &bucket,
            &credentials,
            &parsed.key,
            SIGNED_URL_TTL,
        )
        .await?;
        Ok((!versions.is_empty()).then_some(versions))
    }

    async fn open_version(
        &self,
        file: &Location,
        version_id: &str,
        cancellation: CancellationToken,
    ) -> Result<Option<ProviderReadStream>, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(file)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let mut action = GetObject::new(&bucket, Some(&credentials), &parsed.key);
        action
            .query_mut()
            .insert("versionId", version_id.to_owned());
        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.get(url).send().await.map_err(map_reqwest)?;
        let response = ensure_success(response).await?;
        let stream = response.bytes_stream().map_err(std::io::Error::other);
        Ok(Some(Box::pin(StreamReader::new(stream))))
    }

    /// Copies the version onto its own key, which makes it the newest version.
    async fn restore_version(
        &self,
        file: &Location,
        version_id: &str,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(file)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        self.copy_key(
            &bucket,
            &credentials,
            &parsed.key,
            Some(version_id),
            &parsed.key,
        )
        .await?;
        Ok(true)
    }

    /// A presigned download of one object (task 0539): whoever has the address can read it
    /// until it expires, at most seven days (the Signature V4 limit).
    async fn create_share_link(
        &self,
        item: &Location,
        request: &fm_vfs::ShareLinkRequest,
        cancellation: CancellationToken,
    ) -> Result<Option<String>, VfsError> {
        cancelled(&cancellation)?;
        let refused = |message: &str| VfsError::Io {
            message: message.to_owned(),
        };
        if request.kind != fm_vfs::ShareLinkKind::View
            || request.scope != fm_vfs::ShareLinkScope::Anonymous
        {
            return Err(refused(
                "an S3 link only lets anyone who has it download the file",
            ));
        }
        let lifetime = request
            .expires
            .and_then(|expires| (expires - chrono::Utc::now()).to_std().ok())
            .filter(|lifetime| *lifetime <= MAX_SHARE_LIFETIME + CLOCK_SLACK)
            .ok_or_else(|| refused("an S3 link needs an expiry at most seven days ahead"))?
            .min(MAX_SHARE_LIFETIME);
        let parsed = Parsed::parse(item)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        // Signing needs no server, so ask first: a folder or a missing file would give a
        // link that only fails when somebody else opens it.
        let head = rusty_s3::actions::HeadObject::new(&bucket, Some(&credentials), &parsed.key)
            .sign(SIGNED_URL_TTL);
        ensure_success(self.http.head(head).send().await.map_err(map_reqwest)?).await?;
        Ok(Some(
            GetObject::new(&bucket, Some(&credentials), &parsed.key)
                .sign(lifetime)
                .to_string(),
        ))
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.read_range(entry, 0, None, cancellation).await
    }

    /// One `HEAD` of the object, rather than a listing of its whole prefix.
    async fn identity(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::FileIdentity, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(&entry.location)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let url = rusty_s3::actions::HeadObject::new(&bucket, Some(&credentials), &parsed.key)
            .sign(SIGNED_URL_TTL);
        let response = self.http.head(url).send().await.map_err(map_reqwest)?;
        let response = ensure_success(response).await?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
        };
        let modified_at = header("x-amz-meta-mtime")
            .and_then(|text| text.parse().ok())
            .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
            .or_else(|| {
                header("last-modified")
                    .and_then(|text| chrono::DateTime::parse_from_rfc2822(text).ok())
                    .map(|time| time.with_timezone(&chrono::Utc))
            });
        Ok(fm_vfs::FileIdentity {
            kind: EntryKind::File,
            size: header("content-length").and_then(|text| text.parse().ok()),
            modified_at,
            revision: header("etag").map(str::to_owned),
        })
    }

    fn native_hash_algorithms(&self) -> &'static [fm_vfs::HashAlgorithm] {
        &[fm_vfs::HashAlgorithm::Md5]
    }

    /// The `ETag` of an object uploaded in one request is the MD5 of its content. A multipart
    /// upload's (`<md5>-<parts>`) or an encrypted object's is not, so those answer `None` and the
    /// caller reads the object back (task 0495).
    async fn native_hash(
        &self,
        file: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::NativeHash>, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(file)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let url = rusty_s3::actions::HeadObject::new(&bucket, Some(&credentials), &parsed.key)
            .sign(SIGNED_URL_TTL);
        let response = self.http.head(url).send().await.map_err(map_reqwest)?;
        let response = ensure_success(response).await?;
        let encrypted = response
            .headers()
            .contains_key("x-amz-server-side-encryption")
            && response
                .headers()
                .get("x-amz-server-side-encryption")
                .and_then(|value| value.to_str().ok())
                != Some("AES256");
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .map(|value| value.trim_matches('"').to_owned());
        Ok(match etag {
            Some(etag) if !encrypted => md5_from_etag(&etag).map(|value| fm_vfs::NativeHash {
                algorithm: fm_vfs::HashAlgorithm::Md5,
                value,
            }),
            _ => None,
        })
    }

    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(&entry.location)?;
        let (bucket, credentials) = self.bucket_and_credentials(&parsed.connection_id).await?;
        let mut action = GetObject::new(&bucket, Some(&credentials), &parsed.key);
        let range = match length {
            Some(length) if length > 0 => {
                format!("bytes={offset}-{}", offset + length - 1)
            }
            Some(_) => {
                // A zero-length request still needs a well-formed stream;
                // read a single byte range and let the caller stop after 0
                // bytes rather than sending a malformed `Range` header.
                format!("bytes={offset}-{offset}")
            }
            None => format!("bytes={offset}-"),
        };
        // SigV4 canonicalization requires signed header *names* to be
        // lowercase (a capitalized "Range" produced a signature a real
        // signature-verifying endpoint - unlike the fixture - rejects with
        // 403; caught by the real-endpoint smoke test against local MinIO).
        action.headers_mut().insert("range", range.clone());
        let url = action.sign(SIGNED_URL_TTL);
        let response = self
            .http
            .get(url)
            .header("range", range)
            .send()
            .await
            .map_err(map_reqwest)?;
        let response = ensure_success(response).await?;
        let stream = response.bytes_stream().map_err(std::io::Error::other);
        Ok(Box::pin(StreamReader::new(stream)))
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
                .inspect(&entry_ref(destination.clone()), CancellationToken::new())
                .await
                .is_ok()
        {
            return Err(VfsError::AlreadyExists {
                location: destination.uri.clone(),
            });
        }
        let parsed = Parsed::parse(destination)?;
        self.spawn_upload(&parsed, None, cancellation).await
    }

    async fn open_write_at(
        &self,
        partial: &Location,
        offset: u64,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        cancelled(&cancellation)?;
        let parsed = Parsed::parse(partial)?;
        if !is_private_temporary(&parsed.key) {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::WRITE,
            });
        }
        // Whatever an interrupted run left becomes the object this upload continues from.
        self.seal_partial(&parsed).await?;
        let summary = self
            .inspect(&entry_ref(partial.clone()), CancellationToken::new())
            .await?;
        if summary.size != Some(offset) {
            return Err(VfsError::Io {
                message: format!(
                    "the partial upload holds {:?} bytes, not the {offset} to resume from",
                    summary.size
                ),
            });
        }
        self.spawn_upload(&parsed, Some(offset), cancellation).await
    }

    /// Attempts a real `CopyObject` into `temporary`. Only possible within
    /// one connection (S3 has no cross-bucket/cross-region atomic copy);
    /// callers outside that scope get `Ok(false)` and fall back to
    /// streaming, never an error.
    async fn server_side_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        cancelled(&cancellation)?;
        let from = Parsed::parse(&source.location)?;
        let to = match Parsed::parse(temporary) {
            Ok(parsed) if parsed.connection_id == from.connection_id => parsed,
            _ => return Ok(false),
        };
        let (bucket, credentials) = self.bucket_and_credentials(&from.connection_id).await?;
        self.copy_key(&bucket, &credentials, &from.key, None, &to.key)
            .await?;
        Ok(true)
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
                .inspect(&entry_ref(destination.clone()), CancellationToken::new())
                .await
                .is_ok()
        {
            return Err(VfsError::AlreadyExists {
                location: destination.uri.clone(),
            });
        }
        self.rename(&entry_ref(temporary.clone()), destination, cancellation)
            .await
    }

    /// Discarding a temporary that was never created must succeed: the
    /// operation engine calls this on every cancellation and failure path
    /// (task 0108), matching the local, FTP and SFTP providers, which all
    /// swallow `NotFound` here too.
    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        self.abandon_upload(temporary).await;
        match self
            .remove(
                &entry_ref(temporary.clone()),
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
        let from = Parsed::parse(&source.location)?;
        let to = Parsed::parse(destination_directory)?;
        Ok(from.connection_id == to.connection_id)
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

#[async_trait]
trait MultipartUploadClient: Sync {
    async fn put_object(&self, body: Vec<u8>) -> Result<(), VfsError>;

    async fn create_multipart_upload(&self) -> Result<String, VfsError>;

    async fn upload_part(
        &self,
        upload_id: &str,
        part_number: u16,
        body: Bytes,
    ) -> Result<String, UploadPartError>;

    async fn complete_multipart_upload(
        &self,
        upload_id: &str,
        etags: &[String],
    ) -> Result<(), VfsError>;

    async fn abort_multipart_upload(&self, upload_id: &str) -> Result<(), VfsError>;

    /// Whether a failed or interrupted upload is left in place so a later run can continue it,
    /// instead of aborted (task 0315). Only private temporaries are.
    fn keeps_interrupted_upload(&self) -> bool {
        false
    }

    /// Records `upload_id` where a restarted process can find it.
    async fn remember_upload(&self, _upload_id: &str) -> Result<(), VfsError> {
        Ok(())
    }

    /// Removes the record made by [`Self::remember_upload`].
    async fn forget_upload(&self) {}

    /// Server-side copies bytes `start..=end` of the object being written (the sealed partial)
    /// into `part_number` of `upload_id`, so a resumed upload does not send them again.
    async fn copy_part(
        &self,
        _upload_id: &str,
        _part_number: u16,
        _start: u64,
        _end: u64,
    ) -> Result<String, VfsError> {
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WRITE,
        })
    }
}

struct ReqwestMultipartUploadClient<'a> {
    http: &'a reqwest::Client,
    bucket: &'a Bucket,
    credentials: &'a Credentials,
    key: &'a str,
    /// The key is a private temporary: keep an interrupted upload and record its id.
    resumable: bool,
}

#[async_trait]
impl MultipartUploadClient for ReqwestMultipartUploadClient<'_> {
    fn keeps_interrupted_upload(&self) -> bool {
        self.resumable
    }

    async fn remember_upload(&self, upload_id: &str) -> Result<(), VfsError> {
        if !self.resumable {
            return Ok(());
        }
        let marker = marker_key(self.key);
        let action = PutObject::new(self.bucket, Some(self.credentials), &marker);
        let response = self
            .http
            .put(action.sign(SIGNED_URL_TTL))
            .body(upload_id.to_owned())
            .send()
            .await
            .map_err(map_reqwest)?;
        ensure_success(response).await?;
        Ok(())
    }

    async fn forget_upload(&self) {
        if self.resumable {
            let _ = delete_object_ignoring_not_found(
                self.http,
                self.bucket,
                self.credentials,
                &marker_key(self.key),
            )
            .await;
        }
    }

    async fn copy_part(
        &self,
        upload_id: &str,
        part_number: u16,
        start: u64,
        end: u64,
    ) -> Result<String, VfsError> {
        let source = format!("/{}/{}", self.bucket.name(), encode_copy_source(self.key));
        upload_part_copy(self, upload_id, part_number, &source, start, end).await
    }

    async fn put_object(&self, body: Vec<u8>) -> Result<(), VfsError> {
        let action = PutObject::new(self.bucket, Some(self.credentials), self.key);
        let url = action.sign(SIGNED_URL_TTL);
        let response = self
            .http
            .put(url)
            .body(body)
            .send()
            .await
            .map_err(map_reqwest)?;
        ensure_success(response).await?;
        Ok(())
    }

    async fn create_multipart_upload(&self) -> Result<String, VfsError> {
        let action = self
            .bucket
            .create_multipart_upload(Some(self.credentials), self.key);
        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.post(url).send().await.map_err(map_reqwest)?;
        let response = ensure_success(response).await?;
        let body = response.text().await.map_err(map_reqwest)?;
        let created =
            CreateMultipartUpload::parse_response(&body).map_err(|error| VfsError::Io {
                message: format!("invalid CreateMultipartUpload response: {error}"),
            })?;
        Ok(created.upload_id().to_owned())
    }

    async fn upload_part(
        &self,
        upload_id: &str,
        part_number: u16,
        body: Bytes,
    ) -> Result<String, UploadPartError> {
        let action =
            self.bucket
                .upload_part(Some(self.credentials), self.key, part_number, upload_id);
        let url = action.sign(SIGNED_URL_TTL);
        let response = self
            .http
            .put(url)
            .body(body)
            .send()
            .await
            .map_err(|error| UploadPartError::retryable(map_reqwest(error)))?;
        let retryable = response.status().is_server_error()
            || matches!(
                response.status(),
                reqwest::StatusCode::REQUEST_TIMEOUT | reqwest::StatusCode::TOO_MANY_REQUESTS
            );
        let response = ensure_success(response).await.map_err(|error| {
            if retryable {
                UploadPartError::retryable(error)
            } else {
                UploadPartError::permanent(error)
            }
        })?;
        response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .ok_or_else(|| {
                UploadPartError::permanent(VfsError::Io {
                    message: "S3-compatible endpoint did not return an ETag for an uploaded part"
                        .to_owned(),
                })
            })
    }

    async fn complete_multipart_upload(
        &self,
        upload_id: &str,
        etags: &[String],
    ) -> Result<(), VfsError> {
        let action = self.bucket.complete_multipart_upload(
            Some(self.credentials),
            self.key,
            upload_id,
            etags.iter().map(String::as_str),
        );
        let url = action.sign(SIGNED_URL_TTL);
        let body = action.body();
        let response = self
            .http
            .post(url)
            .body(body)
            .send()
            .await
            .map_err(map_reqwest)?;
        ensure_success(response).await?;
        Ok(())
    }

    async fn abort_multipart_upload(&self, upload_id: &str) -> Result<(), VfsError> {
        let action =
            self.bucket
                .abort_multipart_upload(Some(self.credentials), self.key, upload_id);
        let url = action.sign(SIGNED_URL_TTL);
        let response = self.http.delete(url).send().await.map_err(map_reqwest)?;
        ensure_success(response).await?;
        Ok(())
    }
}

struct UploadPartError {
    source: VfsError,
    retryable: bool,
}

impl UploadPartError {
    fn retryable(source: VfsError) -> Self {
        Self {
            source,
            retryable: true,
        }
    }

    fn permanent(source: VfsError) -> Self {
        Self {
            source,
            retryable: false,
        }
    }
}

/// Reads from `reader` and uploads to `key`, buffering up to `threshold`
/// bytes before deciding between a single `PutObject` and a multipart
/// upload - so a stream of unknown total length never buffers more than
/// `threshold` bytes at once (task 0146's memory requirement).
async fn drive_upload<C, R>(client: &C, threshold: u64, reader: &mut R) -> Result<(), VfsError>
where
    C: MultipartUploadClient + ?Sized,
    R: tokio::io::AsyncRead + Unpin,
{
    use tokio::io::AsyncReadExt;

    let mut buffer = Vec::new();
    let mut chunk = vec![0_u8; 64 * 1024];
    let mut eof = false;
    while (buffer.len() as u64) < threshold {
        let read = reader
            .read(&mut chunk)
            .await
            .map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?;
        if read == 0 {
            eof = true;
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }

    if eof {
        client.put_object(buffer).await
    } else {
        multipart_upload(client, buffer, reader).await
    }
}

async fn multipart_upload<C, R>(
    client: &C,
    first_part: Vec<u8>,
    reader: &mut R,
) -> Result<(), VfsError>
where
    C: MultipartUploadClient + ?Sized,
    R: tokio::io::AsyncRead + Unpin,
{
    let upload_id = client.create_multipart_upload().await?;
    if let Err(error) = client.remember_upload(&upload_id).await {
        let _ = client.abort_multipart_upload(&upload_id).await;
        return Err(error);
    }
    let result = match upload_parts(client, &upload_id, first_part, reader).await {
        Ok(etags) => client.complete_multipart_upload(&upload_id, &etags).await,
        Err(error) => Err(error),
    };
    finish_upload(client, &upload_id, &result).await;
    result
}

/// Continues an interrupted upload (task 0315): the first `prefix` bytes are already in the
/// object being written, so they are copied server-side into a new upload and only the rest of
/// `reader` is sent.
async fn resume_upload<C, R>(client: &C, prefix: u64, reader: &mut R) -> Result<(), VfsError>
where
    C: MultipartUploadClient + ?Sized,
    R: tokio::io::AsyncRead + Unpin,
{
    let upload_id = client.create_multipart_upload().await?;
    if let Err(error) = client.remember_upload(&upload_id).await {
        let _ = client.abort_multipart_upload(&upload_id).await;
        return Err(error);
    }
    let result = async {
        let mut etags = Vec::new();
        for (start, end) in copy_ranges(prefix, MAX_COPY_PART_SIZE) {
            let part_number = u16::try_from(etags.len() + 1).map_err(|_| VfsError::Io {
                message: "too many multipart parts".to_owned(),
            })?;
            etags.push(
                client
                    .copy_part(&upload_id, part_number, start, end)
                    .await?,
            );
        }
        let etags = continue_parts(client, &upload_id, etags, reader).await?;
        client.complete_multipart_upload(&upload_id, &etags).await
    }
    .await;
    finish_upload(client, &upload_id, &result).await;
    result
}

/// Tidies up after an upload: success clears the record; a failure aborts the upload unless it
/// is kept for a later resume.
async fn finish_upload<C>(client: &C, upload_id: &str, result: &Result<(), VfsError>)
where
    C: MultipartUploadClient + ?Sized,
{
    match result {
        Ok(()) => client.forget_upload().await,
        Err(_) if client.keeps_interrupted_upload() => {}
        Err(_) => {
            let _ = client.abort_multipart_upload(upload_id).await;
        }
    }
}

/// Splits `0..length` into inclusive byte ranges for `UploadPartCopy`: as few as `largest` allows,
/// all of similar size so that none but the last can fall under S3's 5 MiB minimum.
fn copy_ranges(length: u64, largest: u64) -> Vec<(u64, u64)> {
    if length == 0 {
        return Vec::new();
    }
    let pieces = length.div_ceil(largest);
    let size = length.div_ceil(pieces);
    (0..pieces)
        .map(|index| (index * size, ((index + 1) * size).min(length) - 1))
        .collect()
}

async fn upload_parts<C, R>(
    client: &C,
    upload_id: &str,
    first_part: Vec<u8>,
    reader: &mut R,
) -> Result<Vec<String>, VfsError>
where
    C: MultipartUploadClient + ?Sized,
    R: tokio::io::AsyncRead + Unpin,
{
    let etag = upload_part_with_retry(client, upload_id, 1, &Bytes::from(first_part)).await?;
    continue_parts(client, upload_id, vec![etag], reader).await
}

/// Uploads the rest of `reader` as parts numbered after `etags`, in 8 MiB chunks.
async fn continue_parts<C, R>(
    client: &C,
    upload_id: &str,
    mut etags: Vec<String>,
    reader: &mut R,
) -> Result<Vec<String>, VfsError>
where
    C: MultipartUploadClient + ?Sized,
    R: tokio::io::AsyncRead + Unpin,
{
    use tokio::io::AsyncReadExt;

    loop {
        let mut next = vec![0_u8; 8 * 1024 * 1024];
        let mut filled = 0;
        loop {
            let read = reader
                .read(&mut next[filled..])
                .await
                .map_err(|error| VfsError::Io {
                    message: error.to_string(),
                })?;
            if read == 0 {
                break;
            }
            filled += read;
            if filled == next.len() {
                break;
            }
        }
        if filled == 0 {
            return Ok(etags);
        }
        next.truncate(filled);
        let part_number = u16::try_from(etags.len() + 1).map_err(|_| VfsError::Io {
            message: "too many multipart parts".to_owned(),
        })?;
        let etag =
            upload_part_with_retry(client, upload_id, part_number, &Bytes::from(next)).await?;
        etags.push(etag);
    }
}

async fn upload_part_with_retry<C>(
    client: &C,
    upload_id: &str,
    part_number: u16,
    body: &Bytes,
) -> Result<String, VfsError>
where
    C: MultipartUploadClient + ?Sized,
{
    for attempt in 1..=MAX_UPLOAD_PART_ATTEMPTS {
        match client
            .upload_part(upload_id, part_number, body.clone())
            .await
        {
            Ok(etag) => return Ok(etag),
            Err(error) if error.retryable && attempt < MAX_UPLOAD_PART_ATTEMPTS => {}
            Err(error) => return Err(error.source),
        }
    }
    unreachable!("the bounded retry loop always returns on its final attempt")
}

/// `UploadPartCopy`: makes bytes `start..=end` of `source` (`/bucket/key`, encoded, with a
/// `?versionId=` when it names a version) part `part_number` of the client's upload.
async fn upload_part_copy(
    client: &ReqwestMultipartUploadClient<'_>,
    upload_id: &str,
    part_number: u16,
    source: &str,
    start: u64,
    end: u64,
) -> Result<String, VfsError> {
    let mut action =
        client
            .bucket
            .upload_part(Some(client.credentials), client.key, part_number, upload_id);
    let range = format!("bytes={start}-{end}");
    // Signed header names must be lowercase (see `read_range`).
    action
        .headers_mut()
        .insert("x-amz-copy-source", source.to_owned());
    action
        .headers_mut()
        .insert("x-amz-copy-source-range", range.clone());
    let response = client
        .http
        .put(action.sign(SIGNED_URL_TTL))
        .header("x-amz-copy-source", source)
        .header("x-amz-copy-source-range", range)
        .send()
        .await
        .map_err(map_reqwest)?;
    let body = ensure_success(response)
        .await?
        .text()
        .await
        .map_err(map_reqwest)?;
    element_text(&body, "ETag").ok_or_else(|| VfsError::Io {
        message: "UploadPartCopy response had no ETag".to_owned(),
    })
}

/// What a copy in parts has to carry over itself: `CreateMultipartUpload` copies no metadata.
struct SourceObject {
    length: u64,
    headers: Vec<(&'static str, String)>,
}

impl S3FileSystemProvider {
    /// Copies an object, or one version of it, within the bucket. S3 refuses `CopyObject` above
    /// 5 GiB, so a larger one is assembled from `UploadPartCopy` ranges.
    async fn copy_key(
        &self,
        bucket: &Bucket,
        credentials: &Credentials,
        source_key: &str,
        version_id: Option<&str>,
        destination_key: &str,
    ) -> Result<(), VfsError> {
        let mut source = format!("/{}/{}", bucket.name(), encode_copy_source(source_key));
        if let Some(version_id) = version_id {
            source.push_str("?versionId=");
            source.push_str(&percent_encode_segment(version_id));
        }
        let object = self
            .source_object(bucket, credentials, source_key, version_id)
            .await?;
        if object.length <= self.single_copy_limit {
            let mut action = PutObject::new(bucket, Some(credentials), destination_key);
            action
                .headers_mut()
                .insert("x-amz-copy-source", source.clone());
            let response = self
                .http
                .put(action.sign(SIGNED_URL_TTL))
                .header("x-amz-copy-source", source)
                .body(Vec::new())
                .send()
                .await
                .map_err(map_reqwest)?;
            ensure_success(response).await?;
            return Ok(());
        }

        let mut action = bucket.create_multipart_upload(Some(credentials), destination_key);
        for (name, value) in &object.headers {
            action.headers_mut().insert(*name, value.clone());
        }
        let mut request = self.http.post(action.sign(SIGNED_URL_TTL));
        for (name, value) in &object.headers {
            request = request.header(*name, value);
        }
        let response = ensure_success(request.send().await.map_err(map_reqwest)?).await?;
        let body = response.text().await.map_err(map_reqwest)?;
        let created =
            CreateMultipartUpload::parse_response(&body).map_err(|error| VfsError::Io {
                message: format!("invalid CreateMultipartUpload response: {error}"),
            })?;
        let upload_id = created.upload_id();
        let client = ReqwestMultipartUploadClient {
            http: &self.http,
            bucket,
            credentials,
            key: destination_key,
            resumable: false,
        };
        let copied = async {
            let mut etags = Vec::new();
            let ranges = copy_ranges(
                object.length,
                self.single_copy_limit.min(MAX_COPY_PART_SIZE),
            );
            for (part_number, (start, end)) in (1_u16..).zip(ranges) {
                etags.push(
                    upload_part_copy(&client, upload_id, part_number, &source, start, end).await?,
                );
            }
            client.complete_multipart_upload(upload_id, &etags).await
        }
        .await;
        if copied.is_err() {
            let _ = client.abort_multipart_upload(upload_id).await;
        }
        copied
    }

    async fn source_object(
        &self,
        bucket: &Bucket,
        credentials: &Credentials,
        key: &str,
        version_id: Option<&str>,
    ) -> Result<SourceObject, VfsError> {
        let mut action = rusty_s3::actions::HeadObject::new(bucket, Some(credentials), key);
        if let Some(version_id) = version_id {
            action
                .query_mut()
                .insert("versionId", version_id.to_owned());
        }
        let url = action.sign(SIGNED_URL_TTL);
        let response =
            ensure_success(self.http.head(url).send().await.map_err(map_reqwest)?).await?;
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(ToOwned::to_owned)
        };
        // A response to HEAD has no body, so only the header tells the length.
        let length = header("content-length")
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| VfsError::Io {
                message: "HeadObject response had no length".to_owned(),
            })?;
        let headers = ["content-type", "x-amz-meta-mtime"]
            .into_iter()
            .filter_map(|name| header(name).map(|value| (name, value)))
            .collect();
        Ok(SourceObject { length, headers })
    }
}

async fn delete_object(
    http: &reqwest::Client,
    bucket: &Bucket,
    credentials: &Credentials,
    key: &str,
) -> Result<(), VfsError> {
    let action = DeleteObject::new(bucket, Some(credentials), key);
    let url = action.sign(SIGNED_URL_TTL);
    let response = http.delete(url).send().await.map_err(map_reqwest)?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(VfsError::NotFound {
            location: key.to_owned(),
        });
    }
    ensure_success(response).await?;
    Ok(())
}

async fn delete_object_ignoring_not_found(
    http: &reqwest::Client,
    bucket: &Bucket,
    credentials: &Credentials,
    key: &str,
) -> Result<(), VfsError> {
    match delete_object(http, bucket, credentials, key).await {
        Ok(()) | Err(VfsError::NotFound { .. }) => Ok(()),
        Err(other) => Err(other),
    }
}

async fn list_all_keys(
    http: &reqwest::Client,
    bucket: &Bucket,
    credentials: &Credentials,
    prefix: &str,
) -> Result<Vec<String>, VfsError> {
    let mut keys = Vec::new();
    let mut continuation: Option<String> = None;
    loop {
        let mut action = bucket.list_objects_v2(Some(credentials));
        action.with_prefix(prefix.to_owned());
        if let Some(token) = &continuation {
            action.with_continuation_token(token.clone());
        }
        let url = action.sign(SIGNED_URL_TTL);
        let response = http.get(url).send().await.map_err(map_reqwest)?;
        let response = ensure_success(response).await?;
        let body = response.text().await.map_err(map_reqwest)?;
        let parsed = ListObjectsV2::parse_response(&body).map_err(|error| VfsError::Io {
            message: format!("invalid ListObjectsV2 response: {error}"),
        })?;
        keys.extend(parsed.contents.into_iter().map(|object| object.key));
        continuation = parsed.next_continuation_token;
        if continuation.is_none() {
            break;
        }
    }
    Ok(keys)
}

fn encode_copy_source(key: &str) -> String {
    key.split('/')
        .map(percent_encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn percent_encode_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

pub(crate) async fn ensure_success(
    response: reqwest::Response,
) -> Result<reqwest::Response, VfsError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    // The request URL carries its signature; errors and logs must not.
    let mut address = response.url().clone();
    address.set_query(None);
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(VfsError::NotFound {
            location: address.to_string(),
        });
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(VfsError::PermissionDenied {
            location: address.to_string(),
        });
    }
    let body = response.text().await.unwrap_or_default();
    Err(VfsError::Io {
        message: format!("S3-compatible endpoint returned {status}: {body}"),
    })
}

pub(crate) fn map_reqwest(error: reqwest::Error) -> VfsError {
    VfsError::Io {
        // The URL carries the request's signature.
        message: error.without_url().to_string(),
    }
}

/// The 16 MD5 bytes an `ETag` spells as 32 hex digits; `None` for a multipart `ETag` or anything else.
fn md5_from_etag(etag: &str) -> Option<Vec<u8>> {
    if etag.len() == 32 {
        fm_vfs::decode_hex(etag)
    } else {
        None
    }
}

fn cancelled(cancellation: &CancellationToken) -> Result<(), VfsError> {
    if cancellation.is_cancelled() {
        Err(VfsError::Cancelled)
    } else {
        Ok(())
    }
}

fn invalid(uri: &str) -> VfsError {
    VfsError::InvalidLocation {
        location: uri.to_owned(),
    }
}

fn entry_ref(location: Location) -> EntryRef {
    EntryRef {
        id: entry_id_for(&location),
        location,
    }
}

fn entry_id_for(location: &Location) -> EntryId {
    EntryId::from(Uuid::new_v5(&Uuid::NAMESPACE_URL, location.uri.as_bytes()))
}

fn directory_name(prefix: &str, parent_prefix: &str) -> Option<String> {
    let rest = prefix.strip_prefix(parent_prefix)?;
    let name = rest.strip_suffix('/')?;
    (!name.is_empty()).then(|| name.to_owned())
}

fn directory_summary(location: Location, name: &str) -> EntrySummary {
    EntrySummary {
        id: entry_id_for(&location),
        location,
        name: name.to_owned(),
        kind: EntryKind::Directory,
        size: None,
        modified_at: None,
        created_at: None,
        hidden: name.starts_with('.'),
        read_only: false,
        extension: None,
        mime_type: None,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    }
}

fn file_summary(location: Location, name: &str, size: u64, last_modified: &str) -> EntrySummary {
    EntrySummary {
        id: entry_id_for(&location),
        location,
        name: name.to_owned(),
        kind: EntryKind::File,
        size: Some(size),
        modified_at: chrono::DateTime::parse_from_rfc3339(last_modified)
            .ok()
            .map(|value| value.with_timezone(&chrono::Utc)),
        created_at: None,
        hidden: name.starts_with('.'),
        read_only: false,
        extension: std::path::Path::new(name)
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_owned),
        mime_type: None,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    }
}

/// A parsed `s3://<connection-id>/<key>` location.
struct Parsed {
    connection_id: String,
    /// Object key relative to the bucket root, without a leading slash.
    /// Empty for the bucket root.
    key: String,
}

impl Parsed {
    fn parse(location: &Location) -> Result<Self, VfsError> {
        if location.provider_id.as_str() != S3_PROVIDER {
            return Err(invalid(&location.uri));
        }
        let remainder = location
            .uri
            .strip_prefix("s3://")
            .ok_or_else(|| invalid(&location.uri))?;
        let (connection_id, path) = remainder
            .split_once('/')
            .ok_or_else(|| invalid(&location.uri))?;
        if connection_id.is_empty() {
            return Err(invalid(&location.uri));
        }
        let key = if path.is_empty() {
            String::new()
        } else {
            let segments = path
                .split('/')
                .map(|segment| decode_percent(segment, location))
                .collect::<Result<Vec<_>, _>>()?;
            segments.join("/")
        };
        Ok(Self {
            connection_id: connection_id.to_owned(),
            key,
        })
    }

    /// The prefix `ListObjectsV2` should filter on: the bucket root lists
    /// with an empty prefix, any other "directory" lists with its key plus
    /// a trailing slash so only its own children match.
    fn list_prefix(&self) -> String {
        if self.key.is_empty() {
            String::new()
        } else {
            format!("{}/", self.key)
        }
    }
}

fn decode_percent(segment: &str, location: &Location) -> Result<String, VfsError> {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).ok();
            if let Some(value) = hex.and_then(|value| u8::from_str_radix(value, 16).ok()) {
                decoded.push(value);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8(decoded).map_err(|_| invalid(&location.uri))
}

/// Whether `key` names a private temporary the engine writes before publishing a copy.
fn is_private_temporary(key: &str) -> bool {
    key.rsplit('/')
        .next()
        .is_some_and(|name| name.starts_with(PRIVATE_TEMPORARY_PREFIX))
}

/// Key of the marker object naming the multipart upload in progress for `key`.
fn marker_key(key: &str) -> String {
    format!("{key}{UPLOAD_MARKER_SUFFIX}")
}

/// Text of the first `<name>` element in an XML body (S3 responses are flat enough for this).
fn element_text(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find(&format!("</{name}>"))?;
    // Servers differ in how they escape the quotes around an ETag.
    Some(
        xml[start..end]
            .replace("&quot;", "\"")
            .replace("&#34;", "\""),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use bytes::Bytes;

    use super::{
        MAX_COPY_PART_SIZE, MultipartUploadClient, UploadPartError, copy_ranges, drive_upload,
        element_text, is_private_temporary, multipart_upload, upload_parts,
    };
    use fm_vfs::VfsError;

    #[derive(Default)]
    struct MockUploadClient {
        put_bodies: Mutex<Vec<Vec<u8>>>,
        upload_results: Mutex<VecDeque<Result<String, UploadPartError>>>,
        uploaded_parts: Mutex<Vec<(u16, Vec<u8>)>>,
        completions: Mutex<Vec<Vec<String>>>,
        completion_error: Mutex<Option<VfsError>>,
        aborts: Mutex<usize>,
    }

    impl MockUploadClient {
        fn with_upload_results(results: Vec<Result<String, UploadPartError>>) -> Self {
            Self {
                upload_results: Mutex::new(results.into()),
                ..Self::default()
            }
        }
    }

    #[async_trait]
    impl MultipartUploadClient for MockUploadClient {
        async fn put_object(&self, body: Vec<u8>) -> Result<(), VfsError> {
            self.put_bodies.lock().unwrap().push(body);
            Ok(())
        }

        async fn create_multipart_upload(&self) -> Result<String, VfsError> {
            Ok("upload-1".to_owned())
        }

        async fn upload_part(
            &self,
            _upload_id: &str,
            part_number: u16,
            body: Bytes,
        ) -> Result<String, UploadPartError> {
            self.uploaded_parts
                .lock()
                .unwrap()
                .push((part_number, body.to_vec()));
            self.upload_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Ok(format!("etag-{part_number}")))
        }

        async fn complete_multipart_upload(
            &self,
            _upload_id: &str,
            etags: &[String],
        ) -> Result<(), VfsError> {
            self.completions.lock().unwrap().push(etags.to_vec());
            match self.completion_error.lock().unwrap().take() {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        async fn abort_multipart_upload(&self, _upload_id: &str) -> Result<(), VfsError> {
            *self.aborts.lock().unwrap() += 1;
            Ok(())
        }
    }

    fn io_error(message: &str) -> VfsError {
        VfsError::Io {
            message: message.to_owned(),
        }
    }

    #[tokio::test]
    async fn drive_upload_uses_single_put_when_input_ends_below_threshold() {
        let client = MockUploadClient::default();
        let mut reader = &b"abc"[..];

        drive_upload(&client, 4, &mut reader).await.unwrap();

        assert_eq!(*client.put_bodies.lock().unwrap(), vec![b"abc".to_vec()]);
        assert!(client.uploaded_parts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn drive_upload_uses_multipart_when_input_reaches_threshold() {
        let client = MockUploadClient::default();
        let mut reader = &b"abcde"[..];

        drive_upload(&client, 4, &mut reader).await.unwrap();

        assert!(client.put_bodies.lock().unwrap().is_empty());
        assert_eq!(
            *client.uploaded_parts.lock().unwrap(),
            vec![(1, b"abcde".to_vec())]
        );
        assert_eq!(
            *client.completions.lock().unwrap(),
            vec![vec!["etag-1".to_owned()]]
        );
    }

    #[tokio::test]
    async fn upload_parts_retries_a_transient_part_failure() {
        let client = MockUploadClient::with_upload_results(vec![
            Err(UploadPartError::retryable(io_error("temporary"))),
            Ok("etag-1".to_owned()),
        ]);
        let mut reader = &b""[..];

        let etags = upload_parts(&client, "upload-1", b"first".to_vec(), &mut reader)
            .await
            .unwrap();

        assert_eq!(etags, vec!["etag-1"]);
        assert_eq!(client.uploaded_parts.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn upload_parts_stops_after_a_permanent_part_failure() {
        let client = MockUploadClient::with_upload_results(vec![Err(UploadPartError::permanent(
            io_error("missing ETag"),
        ))]);
        let mut reader = &b""[..];

        let result = upload_parts(&client, "upload-1", b"first".to_vec(), &mut reader).await;

        assert!(matches!(result, Err(VfsError::Io { .. })));
        assert_eq!(client.uploaded_parts.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn multipart_upload_aborts_after_part_retries_are_exhausted() {
        let client = MockUploadClient::with_upload_results(vec![
            Err(UploadPartError::retryable(io_error("temporary 1"))),
            Err(UploadPartError::retryable(io_error("temporary 2"))),
            Err(UploadPartError::retryable(io_error("temporary 3"))),
        ]);
        let mut reader = &b""[..];

        let result = multipart_upload(&client, b"first".to_vec(), &mut reader).await;

        assert!(matches!(result, Err(VfsError::Io { .. })));
        assert_eq!(client.uploaded_parts.lock().unwrap().len(), 3);
        assert_eq!(*client.aborts.lock().unwrap(), 1);
        assert!(client.completions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn multipart_upload_aborts_after_a_later_part_fails() {
        let client = MockUploadClient::with_upload_results(vec![
            Ok("etag-1".to_owned()),
            Err(UploadPartError::permanent(io_error("part 2 failed"))),
        ]);
        let mut reader = &b"second"[..];

        let result = multipart_upload(&client, b"first".to_vec(), &mut reader).await;

        assert!(matches!(result, Err(VfsError::Io { .. })));
        assert_eq!(
            *client.uploaded_parts.lock().unwrap(),
            vec![(1, b"first".to_vec()), (2, b"second".to_vec())]
        );
        assert_eq!(*client.aborts.lock().unwrap(), 1);
        assert!(client.completions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn multipart_upload_aborts_when_completion_fails() {
        let client = MockUploadClient {
            completion_error: Mutex::new(Some(io_error("completion failed"))),
            ..MockUploadClient::default()
        };
        let mut reader = &b""[..];

        let result = multipart_upload(&client, b"first".to_vec(), &mut reader).await;

        assert!(matches!(result, Err(VfsError::Io { .. })));
        assert_eq!(
            *client.completions.lock().unwrap(),
            vec![vec!["etag-1".to_owned()]]
        );
        assert_eq!(*client.aborts.lock().unwrap(), 1);
    }

    #[test]
    fn copy_ranges_cover_the_prefix_exactly_in_similar_sized_pieces() {
        assert!(copy_ranges(0, MAX_COPY_PART_SIZE).is_empty());
        assert_eq!(copy_ranges(13, MAX_COPY_PART_SIZE), vec![(0, 12)]);
        let prefix = MAX_COPY_PART_SIZE + 10 * 1024 * 1024;
        let ranges = copy_ranges(prefix, MAX_COPY_PART_SIZE);
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].0, 0);
        assert_eq!(ranges[0].1 + 1, ranges[1].0);
        assert_eq!(ranges[1].1 + 1, prefix);
        assert!(ranges.iter().all(|(a, b)| b - a + 1 >= 5 * 1024 * 1024));
    }

    #[test]
    fn only_engine_temporaries_are_private_temporaries() {
        assert!(is_private_temporary("dir/.fm-copy-1234"));
        assert!(is_private_temporary(".fm-copy-1234"));
        assert!(!is_private_temporary("dir/.fm-copy-1234/child"));
        assert!(!is_private_temporary("dir/report.fm-copy-1"));
    }

    #[test]
    fn element_text_reads_a_flat_xml_element() {
        let xml = "<CopyPartResult><ETag>&quot;abc&quot;</ETag></CopyPartResult>";
        assert_eq!(element_text(xml, "ETag").as_deref(), Some("\"abc\""));
        assert_eq!(element_text(xml, "Missing"), None);
        let numeric = "<CopyPartResult><ETag>&#34;abc&#34;</ETag></CopyPartResult>";
        assert_eq!(element_text(numeric, "ETag").as_deref(), Some("\"abc\""));
    }
}

#[cfg(test)]
mod etag_tests {
    use super::md5_from_etag;

    #[test]
    fn a_single_request_etag_is_an_md5_and_a_multipart_one_is_not() {
        assert_eq!(
            md5_from_etag("5eb63bbbe01eeed093cb22bb8f5acdc3"),
            Some(vec![
                0x5e, 0xb6, 0x3b, 0xbb, 0xe0, 0x1e, 0xee, 0xd0, 0x93, 0xcb, 0x22, 0xbb, 0x8f, 0x5a,
                0xcd, 0xc3
            ])
        );
        assert_eq!(md5_from_etag("5eb63bbbe01eeed093cb22bb8f5acdc3-4"), None);
        assert_eq!(md5_from_etag("fixture"), None);
    }
}
