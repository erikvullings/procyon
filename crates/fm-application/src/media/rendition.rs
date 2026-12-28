//! Viewer renditions of pictures a web view cannot decode (task 0502): HEIC, AVIF, TIFF, RAW and
//! PSD as a screen-sized or full-size JPEG, PNG or WebP.
//!
//! A screen-sized request is first offered to a provider that makes reduced copies itself. HEIF
//! then goes to the platform's decoder (a remote file through a private temporary copy), and
//! everything else, or whatever the platform cannot draw, is decoded by `fm-metadata` from ranged
//! reads. Cloud placeholders are never downloaded. Results share the thumbnail cache.

use std::io::{self, Cursor, Read, Seek, SeekFrom, Write as _};
use std::path::PathBuf;
use std::sync::Arc;

use fm_archive::RangeReader;
use fm_domain::{EntryId, Location};
use fm_metadata::{
    MAX_RENDITION_EDGE, RenditionFormat, ThumbnailCache, is_platform_rendition_extension,
    is_rendition_extension, render_picture, render_rendition,
};
use fm_platform::{PlatformAdapter, PlatformCapabilities, PlatformError};
use fm_vfs::{EntryRef, FileIdentity, MAX_PREVIEW_EDGE, ProviderRegistry};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::preview::provider_preview;
use crate::media::thumbnail_partial::Budgeted;
use crate::media::thumbnails::{plain_file, read_whole_file_within, refuse_online_only};

/// Renditions made at once: one can hold a large picture in memory.
const MAX_CONCURRENT_RENDITIONS: usize = 2;
/// Most bytes one rendition reads from its source.
const MAX_SOURCE_BYTES: u64 = 512 * 1024 * 1024;
/// A result larger than this share of the cache is not kept: it would push out the thumbnails.
const CACHE_SHARE: u64 = 4;

/// Makes renditions and keeps them in the thumbnail cache.
pub(crate) struct RenditionService {
    cache: Arc<ThumbnailCache>,
    platform: Arc<dyn PlatformAdapter>,
    semaphore: Arc<Semaphore>,
}

/// The bytes of a file, as ranged reads or already read whole.
enum Source {
    Ranged(Budgeted),
    Whole(Cursor<Vec<u8>>),
}

impl Read for Source {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Source::Ranged(reader) => reader.read(buffer),
            Source::Whole(reader) => reader.read(buffer),
        }
    }
}

impl Seek for Source {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        match self {
            Source::Ranged(reader) => reader.seek(target),
            Source::Whole(reader) => reader.seek(target),
        }
    }
}

/// One picture to draw.
struct Request<'a> {
    providers: &'a ProviderRegistry,
    location: &'a Location,
    extension: String,
    identity: Option<FileIdentity>,
    max_px: Option<u32>,
    format: RenditionFormat,
}

/// What asking the platform came to.
enum Drawn {
    Made(Vec<u8>),
    Nothing,
    /// No answer this time; whatever is drawn instead is not kept.
    GaveUp,
}

impl RenditionService {
    pub(crate) fn new(cache: Arc<ThumbnailCache>, platform: Arc<dyn PlatformAdapter>) -> Self {
        Self {
            cache,
            platform,
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_RENDITIONS)),
        }
    }

    /// The rendition of the picture at `location`, at most `max_px` long, or in full size.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::InvalidRequest`] for another kind of file or a zero size, and
    /// [`ApplicationError::NotFound`] when the picture cannot be drawn.
    pub(crate) async fn render(
        &self,
        providers: &ProviderRegistry,
        location: &Location,
        max_px: Option<u32>,
        format: RenditionFormat,
    ) -> Result<Vec<u8>, ApplicationError> {
        let extension = location
            .name()
            .ok()
            .and_then(|name| {
                let extension = std::path::Path::new(&name).extension()?;
                Some(extension.to_string_lossy().to_ascii_lowercase())
            })
            .filter(|extension| is_rendition_extension(extension))
            .ok_or_else(|| {
                ApplicationError::InvalidRequest("this kind of file has no rendition".to_owned())
            })?;
        if max_px == Some(0) {
            return Err(ApplicationError::InvalidRequest(
                "`maxPx` must be at least 1".to_owned(),
            ));
        }
        let identity = plain_file(providers, location)
            .await
            .map(|(_, identity)| identity);
        let request = Request {
            providers,
            location,
            extension,
            identity,
            max_px,
            format,
        };
        // A vault's pictures are never cached: the cache is unencrypted (task 0535).
        let key = (location.provider_id.as_str() != fm_vfs_vault::SCHEME)
            .then(|| cache_key(&request))
            .flatten();
        if let Some(cached) = key.as_ref().and_then(|key| self.cache.get(key)) {
            return Ok(cached);
        }
        // Only drawing waits its turn.
        let permit = Arc::new(
            Arc::clone(&self.semaphore)
                .acquire_owned()
                .await
                .map_err(|_| ApplicationError::Internal)?,
        );
        let (bytes, keep) = self.draw(&request, permit).await?;
        if let Some(key) = key.filter(|_| keep)
            && bytes.len() as u64 <= self.cache.max_total_bytes() / CACHE_SHARE
        {
            // Best-effort: the caller has its bytes either way.
            let _ = self.cache.put(&key, &bytes);
        }
        Ok(bytes)
    }

    /// The rendition and whether it is as good as this host can make it.
    async fn draw(
        &self,
        request: &Request<'_>,
        permit: Arc<OwnedSemaphorePermit>,
    ) -> Result<(Vec<u8>, bool), ApplicationError> {
        let &Request {
            providers,
            location,
            max_px,
            format,
            ..
        } = request;
        refuse_online_only(providers, location).await?;
        // Dropping this future (the viewer moved on) stops the reads.
        let cancellation = CancellationToken::new();
        let _stop_on_drop = cancellation.clone().drop_guard();
        if let Some(edge) = max_px.filter(|edge| *edge <= MAX_PREVIEW_EDGE)
            && let Some(preview) =
                provider_preview(providers, location, edge, &cancellation).await?
        {
            let permit = Arc::clone(&permit);
            let bytes = blocking(permit, move || {
                render_picture(&preview.bytes, Some(edge), format)
            })
            .await?;
            return Ok((bytes, true));
        }
        let keep = match self.draw_by_platform(request, Arc::clone(&permit)).await {
            Drawn::Made(bytes) => return Ok((bytes, true)),
            Drawn::Nothing => true,
            Drawn::GaveUp => false,
        };
        let source = open_source(request, cancellation).await?;
        let extension = request.extension.clone();
        let bytes = blocking(permit, move || {
            render_rendition(source, &extension, max_px, format)
        })
        .await?;
        Ok((bytes, keep))
    }

    async fn draw_by_platform(
        &self,
        request: &Request<'_>,
        permit: Arc<OwnedSemaphorePermit>,
    ) -> Drawn {
        let location = request.location;
        // A vault's content never leaves memory.
        if !is_platform_rendition_extension(&request.extension)
            || location.provider_id.as_str() == fm_vfs_vault::SCHEME
            || !self
                .platform
                .capabilities()
                .contains(PlatformCapabilities::THUMBNAILS)
            // Asked before a remote file is copied for it.
            || !location
                .name()
                .is_ok_and(|name| self.platform.can_thumbnail(std::path::Path::new(&name)))
        {
            return Drawn::Nothing;
        }
        let local: Option<PathBuf> = (location.provider_id.as_str() == "local")
            .then(|| location.to_native_path().ok())
            .flatten();
        let copy = match &local {
            Some(_) => None,
            None => match temporary_copy(request).await {
                Some(copy) => Some(copy),
                None => return Drawn::Nothing,
            },
        };
        let Some(path) = local.or_else(|| copy.as_ref().map(|copy| copy.path().to_path_buf()))
        else {
            return Drawn::Nothing;
        };
        let platform = Arc::clone(&self.platform);
        let (max_px, format) = (request.max_px, request.format);
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            // Held until the generator has read it.
            let _copy = copy;
            match platform.thumbnail(&path, max_px.unwrap_or(MAX_RENDITION_EDGE)) {
                Ok(bytes) => {
                    render_picture(&bytes, max_px, format).map_or(Drawn::Nothing, Drawn::Made)
                }
                Err(PlatformError::TimedOut { .. }) => Drawn::GaveUp,
                Err(_) => Drawn::Nothing,
            }
        })
        .await
        .unwrap_or(Drawn::GaveUp)
    }
}

fn cache_key(request: &Request<'_>) -> Option<String> {
    let identity = request.identity.as_ref()?;
    let size = request
        .max_px
        .map_or_else(|| "full".to_owned(), |edge| edge.to_string());
    Some(ThumbnailCache::rendition_key(
        &request.location.provider_id.to_string(),
        &request.location.uri,
        identity.size?,
        identity.modified_at?.timestamp_millis(),
        identity.revision.as_deref(),
        &format!("{size}-{}", request.format.as_str()),
    ))
}

/// Runs a decoder off the async runtime, holding `permit` until it is done.
async fn blocking(
    permit: Arc<OwnedSemaphorePermit>,
    work: impl FnOnce() -> Result<Vec<u8>, fm_metadata::RenditionError> + Send + 'static,
) -> Result<Vec<u8>, ApplicationError> {
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    // A decoder that panicked on a hostile file has nothing to offer.
    .map_err(|_| ApplicationError::NotFound)?
    .map_err(|_| ApplicationError::NotFound)
}

/// Ranged reads where the provider has them, else the whole file, both bounded.
async fn open_source(
    request: &Request<'_>,
    cancellation: CancellationToken,
) -> Result<Source, ApplicationError> {
    let length = request.identity.as_ref().and_then(|identity| identity.size);
    if let Some(length) = length {
        let entry = EntryRef {
            id: EntryId::new(),
            location: request.location.clone(),
        };
        let provider = request.providers.resolve(request.location)?;
        if let Ok(reader) = RangeReader::new(provider, entry, length, cancellation) {
            return Ok(Source::Ranged(Budgeted::new(reader, MAX_SOURCE_BYTES)));
        }
    }
    let bytes =
        read_whole_file_within(request.providers, request.location, MAX_SOURCE_BYTES).await?;
    Ok(Source::Whole(Cursor::new(bytes)))
}

/// The file as a temporary local one, readable by this user only, for the platform's decoder.
async fn temporary_copy(request: &Request<'_>) -> Option<tempfile::NamedTempFile> {
    let bytes = read_whole_file_within(request.providers, request.location, MAX_SOURCE_BYTES)
        .await
        .ok()?;
    let suffix = format!(".{}", request.extension);
    tokio::task::spawn_blocking(move || {
        let mut file = tempfile::Builder::new().suffix(&suffix).tempfile().ok()?;
        file.write_all(&bytes).ok()?;
        Some(file)
    })
    .await
    .ok()?
}

#[cfg(test)]
mod tests;
