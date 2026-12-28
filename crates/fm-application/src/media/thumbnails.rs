//! Thumbnail generation for images, CBZ/CBR comic-archive first pages, video,
//! PDF, RAW, PSD, SVG, HEIF and Office files (tasks 0134, 0501).
//!
//! Local files of some formats are first offered to the platform's generator (see `platform`).
//! Everything else, and every remote file, is provider-agnostic: decodes already-read bytes with
//! `fm-metadata`'s pure-Rust pipelines, so it works for any [`FileSystemProvider`] that
//! supports [`ProviderCapabilities::READ`] (local today; archive entries
//! reuse the same path; in principle a future remote provider too), not
//! just local files. CBZ/CBR are not decoded directly here - a `.cbz`/`.cbr`
//! entry's first page is fetched by resolving the existing `archive://`
//! provider (already used for browsing ZIP/7z/RAR archives, task
//! 0104/fm-archive) and reading its first image entry, exactly as
//! [`fm_domain::Location`]'s own archive-URI convention already lets the
//! frontend browse into these files
//! (`frontend/src/features/navigation/archive-location.ts`).

mod failures;
mod platform;
pub(super) mod sources;

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use failures::Failures;
use fm_domain::{EntryId, EntryKind, Location};
use fm_metadata::{
    GeneratedThumbnail, MAX_SOURCE_BYTES, ThumbnailCache, ThumbnailError, ThumbnailSize,
    generate_heif_thumbnail, generate_image_thumbnail_within, generate_pdf_thumbnail_within,
    generate_psd_thumbnail, generate_svg_thumbnail, generate_video_thumbnail_within,
    thumbnail_content_type,
};
use fm_platform::{FallbackPlatformAdapter, PlatformAdapter};
use fm_vfs::{EntryRef, FileIdentity, ProviderRegistry};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::thumbnail_partial::{Partial, partial_thumbnail, raw_thumbnail_of};
use platform::Platform;
pub(crate) use platform::is_platform_only_extension;
pub(in crate::media) use sources::read_file_prefix;
pub(crate) use sources::read_whole_file;
use sources::{SourceKind, extension_of, is_known_file_extension, read_source_bytes};
pub(super) use sources::{read_whole_file_within, refuse_online_only};

/// Maximum thumbnail generations allowed to run concurrently, so scrolling a
/// directory of thousands of images doesn't spawn unbounded CPU-bound decode
/// work at once (task 0134 acceptance criteria: "...doesn't stall the UI").
const MAX_CONCURRENT_GENERATIONS: usize = 4;

/// Maximum total bytes the on-disk thumbnail cache may occupy.
const MAX_CACHE_BYTES: u64 = 1024 * 1024 * 1024;

/// Owns the on-disk thumbnail cache and the generation concurrency budget.
pub(crate) struct ThumbnailService {
    cache: Arc<ThumbnailCache>,
    semaphore: Arc<Semaphore>,
    /// Largest file read whole to make a tile (the `thumbnailMaxSourceMib` setting).
    max_source_bytes: AtomicU64,
    /// Asked first for some formats of local files.
    platform: Arc<dyn PlatformAdapter>,
    /// Identity keys that had no thumbnail lately.
    failures: Failures,
}

impl ThumbnailService {
    pub(crate) fn new(cache_root: impl Into<std::path::PathBuf>) -> Self {
        Self {
            cache: Arc::new(ThumbnailCache::new(cache_root, MAX_CACHE_BYTES)),
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_GENERATIONS)),
            max_source_bytes: AtomicU64::new(MAX_SOURCE_BYTES),
            platform: Arc::new(FallbackPlatformAdapter),
            failures: Failures::default(),
        }
    }

    /// Uses `platform`'s thumbnail generator where it adds formats.
    pub(crate) fn with_platform(mut self, platform: Arc<dyn PlatformAdapter>) -> Self {
        self.platform = platform;
        self
    }

    /// The on-disk cache, which viewer renditions share (task 0502): one size bound, one "clear".
    pub(crate) fn cache(&self) -> Arc<ThumbnailCache> {
        Arc::clone(&self.cache)
    }

    /// Applies the thumbnail settings: the largest file read whole and the cache size, in MiB.
    pub(crate) fn configure(&self, max_source_mib: u32, cache_mib: u32) {
        const MIB: u64 = 1024 * 1024;
        self.max_source_bytes
            .store(u64::from(max_source_mib.max(1)) * MIB, Ordering::Relaxed);
        self.cache
            .set_max_total_bytes(u64::from(cache_mib.max(16)) * MIB);
        // A file that was too large may not be any more.
        self.failures.clear();
    }

    /// Deletes every cached thumbnail; returns the bytes freed.
    pub(crate) fn clear_cache(&self) -> u64 {
        self.failures.clear();
        self.cache.clear()
    }

    /// Generates (or reuses a cached) thumbnail for `location` at `size`.
    ///
    /// Dropping the future (the caller went away, for example a row scrolled out of view) drops
    /// the work: a queued request leaves the queue and reads stop. A decode already running
    /// finishes, holding its slot until then.
    pub(crate) async fn thumbnail(
        &self,
        providers: &ProviderRegistry,
        location: &Location,
        size: ThumbnailSize,
    ) -> Result<GeneratedThumbnail, ApplicationError> {
        let permit = Arc::new(
            Arc::clone(&self.semaphore)
                .acquire_owned()
                .await
                .map_err(|_| ApplicationError::Internal)?,
        );

        // Task 0500: a file with a known size and modification time is keyed by that identity, so
        // a cache hit reads no source bytes at all (scrolling back over a NAS re-downloads nothing).
        // A vault's pictures are never cached: the cache is unencrypted (task 0535).
        let cacheable = location.provider_id.as_str() != fm_vfs_vault::SCHEME;
        let file = plain_file(providers, location).await;
        let identity = file
            .as_ref()
            .filter(|_| cacheable)
            .and_then(|(_, identity)| identity_key(location, identity, size));
        if let Some(key) = &identity
            && let Some(cached) = self.cache.get(key)
        {
            return Ok(GeneratedThumbnail {
                content_type: thumbnail_content_type(&cached),
                bytes: cached,
            });
        }

        if identity
            .as_deref()
            .is_some_and(|key| self.failures.contains(key))
        {
            return Err(ApplicationError::NotFound);
        }
        // Checked here so that a placeholder, which may be downloaded later without changing its
        // identity, is never remembered as a failure.
        if file.is_some() {
            refuse_online_only(providers, location).await?;
        }
        let mut request = Request {
            providers,
            location,
            size,
            file,
            identity,
            cacheable,
            gave_up: false,
        };
        let result = self.generate(&mut request, permit).await;
        if matches!(result, Err(ApplicationError::NotFound))
            && !request.gave_up
            && let Some(key) = request.identity
        {
            self.failures.insert(key);
        }
        result
    }

    /// Makes the thumbnail no cache had, and keeps it.
    async fn generate(
        &self,
        request: &mut Request<'_>,
        permit: Arc<OwnedSemaphorePermit>,
    ) -> Result<GeneratedThumbnail, ApplicationError> {
        let &mut Request {
            providers,
            location,
            size,
            cacheable,
            ..
        } = request;
        let limit = self.max_source_bytes.load(Ordering::Relaxed);
        if let Some((extension, facts)) = &request.file {
            // Task 0501: the platform draws formats we cannot, reading the file itself.
            match platform::thumbnail(
                &self.platform,
                location,
                extension,
                size,
                Arc::clone(&permit),
            )
            .await
            {
                Platform::Made(generated) => {
                    if let Some(key) = &request.identity {
                        let _ = self.cache.put(key, &generated.bytes);
                    }
                    return Ok(generated);
                }
                Platform::GaveUp => request.gave_up = true,
                Platform::Nothing => {}
            }
            // Task 0500: formats that hold a preview, or can be navigated, are read in parts; the
            // size cap does not apply to them.
            if let Some(length) = facts.size {
                match partial_thumbnail(
                    providers,
                    location,
                    extension,
                    length,
                    size,
                    Arc::clone(&permit),
                )
                .await
                {
                    Partial::Made(generated) => {
                        if !request.gave_up
                            && let Some(key) = &request.identity
                        {
                            let _ = self.cache.put(key, &generated.bytes);
                        }
                        return Ok(generated);
                    }
                    Partial::Nothing => return Err(ApplicationError::NotFound),
                    Partial::FullRead => {}
                }
            }
        }

        let (source_bytes, kind) = read_source_bytes(providers, location, size, limit).await?;

        let key = match request.identity.clone() {
            Some(key) => key,
            None => {
                let key = ThumbnailCache::cache_key(&source_bytes, size);
                // Image thumbnails keep transparency (as PNG) since the cache was keyed only by
                // content and size: entries written earlier are JPEGs with a black background
                // where the image was transparent, so image keys carry a marker that retires
                // them. Video and PDF are unchanged.
                if matches!(kind, SourceKind::Image) {
                    format!("{key}-alpha")
                } else {
                    key
                }
            }
        };
        if cacheable && let Some(cached) = self.cache.get(&key) {
            return Ok(GeneratedThumbnail {
                content_type: thumbnail_content_type(&cached),
                bytes: cached,
            });
        }

        let generated = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            match kind {
                SourceKind::Image => generate_image_thumbnail_within(&source_bytes, size, limit),
                SourceKind::Video => generate_video_thumbnail_within(&source_bytes, size, limit),
                SourceKind::Pdf => generate_pdf_thumbnail_within(&source_bytes, size, limit),
                SourceKind::Raw => raw_thumbnail_of(&source_bytes, size),
                SourceKind::Heif => generate_heif_thumbnail(Cursor::new(&source_bytes), size),
                SourceKind::Psd => generate_psd_thumbnail(Cursor::new(&source_bytes), size),
                SourceKind::Svg => generate_svg_thumbnail(&source_bytes, size),
            }
        })
        .await
        // A decoder that panicked on a hostile file has nothing to offer.
        .map_err(|_| ApplicationError::NotFound)?
        .map_err(|error| {
            // Not remembered as a failure: it may only have been busy.
            request.gave_up |= matches!(error, ThumbnailError::Unfinished);
            map_thumbnail_error(error)
        })?;

        // Best-effort: a cache-write failure (e.g. a full disk) must not
        // fail the request, since the caller already has the bytes it asked
        // for. The next request for the same key just regenerates.
        if cacheable && !request.gave_up {
            let _ = self.cache.put(&key, &generated.bytes);
        }

        Ok(generated)
    }
}

/// One thumbnail to make.
struct Request<'a> {
    providers: &'a ProviderRegistry,
    location: &'a Location,
    size: ThumbnailSize,
    /// A plain file's extension and identity.
    file: Option<(String, FileIdentity)>,
    identity: Option<String>,
    cacheable: bool,
    /// The platform or our renderer did not answer: nothing made or missed this time is cached or
    /// remembered.
    gave_up: bool,
}

/// The extension and identity of a plain file with a known extension. `None` for a folder (its
/// cover depends on its contents), another kind of file, or a failed request.
pub(super) async fn plain_file(
    providers: &ProviderRegistry,
    location: &Location,
) -> Option<(String, FileIdentity)> {
    let extension = extension_of(&location.name().ok()?)?;
    if !is_known_file_extension(&extension) {
        return None;
    }
    let provider = providers.resolve(location).ok()?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    let identity = provider
        .identity(&entry, CancellationToken::new())
        .await
        .ok()?;
    (identity.kind == EntryKind::File).then_some((extension, identity))
}

/// The identity cache key (task 0500), or `None` when the provider reports no size or
/// modification time and the content has to be hashed instead.
fn identity_key(
    location: &Location,
    identity: &FileIdentity,
    size: ThumbnailSize,
) -> Option<String> {
    Some(ThumbnailCache::identity_key(
        &location.provider_id.to_string(),
        &location.uri,
        identity.size?,
        identity.modified_at?.timestamp_millis(),
        identity.revision.as_deref(),
        size,
    ))
}

/// Every [`ThumbnailError`] is a "no thumbnail available" outcome from the
/// caller's point of view, exactly like [`crate::settings::platform_mapping::map_file_icon_error`]
/// treats [`fm_platform::PlatformError::Unsupported`] - reported as
/// [`ApplicationError::NotFound`] so hosts return 404 and the frontend
/// falls back to the generic type icon, not as a hard failure.
fn map_thumbnail_error(_error: ThumbnailError) -> ApplicationError {
    ApplicationError::NotFound
}

#[cfg(test)]
mod tests;
