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

mod platform;

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fm_domain::{EntryId, EntryKind, Location};
use fm_metadata::{
    GeneratedThumbnail, MAX_SOURCE_BYTES, MAX_SVG_BYTES, ThumbnailCache, ThumbnailError,
    ThumbnailSize, generate_heif_thumbnail, generate_image_thumbnail_within,
    generate_pdf_thumbnail_within, generate_psd_thumbnail, generate_svg_thumbnail,
    generate_video_thumbnail_within, is_supported_audio_extension, is_supported_heif_extension,
    is_supported_image_extension, is_supported_pdf_extension, is_supported_psd_extension,
    is_supported_raw_preview_extension, is_supported_svg_extension, is_supported_video_extension,
    read_embedded_picture, thumbnail_content_type,
};
use fm_platform::{FallbackPlatformAdapter, PlatformAdapter};
use fm_vfs::{EntryRef, FileIdentity, ListOptions, ProviderCapabilities, ProviderRegistry};
use tokio::io::AsyncReadExt;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::files::file_editor::read_stream_error;
use crate::media::thumbnail_partial::{Partial, partial_thumbnail, raw_thumbnail_of};
pub(crate) use platform::is_platform_only_extension;

/// Maximum thumbnail generations allowed to run concurrently, so scrolling a
/// directory of thousands of images doesn't spawn unbounded CPU-bound decode
/// work at once (task 0134 acceptance criteria: "...doesn't stall the UI").
const MAX_CONCURRENT_GENERATIONS: usize = 4;

/// Entries read per listing page, and in total, when looking for a folder's cover, so a huge
/// directory is never walked just to draw one tile.
const FOLDER_PROBE_PAGE_SIZE: usize = 512;
const FOLDER_PROBE_MAX_ENTRIES: usize = 2048;

/// Longest a folder or audio probe may take; a slow remote listing gives up (icon fallback)
/// instead of holding one of the few generation slots.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Leading bytes read from an audio file when looking for its embedded picture.
const AUDIO_PICTURE_PROBE_BYTES: usize = 4 * 1024 * 1024;

/// Second, larger read tried only when the first found no picture and was cut short, because a
/// tag with big artwork can run past the first read.
const AUDIO_PICTURE_RETRY_BYTES: usize = 16 * 1024 * 1024;

/// Tracks of one folder tried for an embedded picture before giving up.
const MAX_TRACKS_PROBED: usize = 3;

/// Maximum total bytes the on-disk thumbnail cache may occupy.
const MAX_CACHE_BYTES: u64 = 1024 * 1024 * 1024;

/// Owns the on-disk thumbnail cache and the generation concurrency budget.
pub(crate) struct ThumbnailService {
    cache: ThumbnailCache,
    semaphore: Arc<Semaphore>,
    /// Largest file read whole to make a tile (the `thumbnailMaxSourceMib` setting).
    max_source_bytes: AtomicU64,
    /// Asked first for some formats of local files.
    platform: Arc<dyn PlatformAdapter>,
}

impl ThumbnailService {
    pub(crate) fn new(cache_root: impl Into<std::path::PathBuf>) -> Self {
        Self {
            cache: ThumbnailCache::new(cache_root, MAX_CACHE_BYTES),
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_GENERATIONS)),
            max_source_bytes: AtomicU64::new(MAX_SOURCE_BYTES),
            platform: Arc::new(FallbackPlatformAdapter),
        }
    }

    /// Uses `platform`'s thumbnail generator where it adds formats.
    pub(crate) fn with_platform(mut self, platform: Arc<dyn PlatformAdapter>) -> Self {
        self.platform = platform;
        self
    }

    /// Applies the thumbnail settings: the largest file read whole and the cache size, in MiB.
    pub(crate) fn configure(&self, max_source_mib: u32, cache_mib: u32) {
        const MIB: u64 = 1024 * 1024;
        self.max_source_bytes
            .store(u64::from(max_source_mib.max(1)) * MIB, Ordering::Relaxed);
        self.cache
            .set_max_total_bytes(u64::from(cache_mib.max(16)) * MIB);
    }

    /// Deletes every cached thumbnail; returns the bytes freed.
    pub(crate) fn clear_cache(&self) -> u64 {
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

        let limit = self.max_source_bytes.load(Ordering::Relaxed);
        if let Some((extension, facts)) = &file {
            refuse_online_only(providers, location).await?;
            // Task 0501: the platform draws formats we cannot, reading the file itself.
            if let Some(generated) = platform::thumbnail(
                &self.platform,
                location,
                extension,
                size,
                Arc::clone(&permit),
            )
            .await
            {
                if let Some(key) = &identity {
                    let _ = self.cache.put(key, &generated.bytes);
                }
                return Ok(generated);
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
                        if let Some(key) = &identity {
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

        let key = match identity {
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
        .map_err(|_| ApplicationError::Internal)?
        .map_err(map_thumbnail_error)?;

        // Best-effort: a cache-write failure (e.g. a full disk) must not
        // fail the request, since the caller already has the bytes it asked
        // for. The next request for the same key just regenerates.
        if cacheable {
            let _ = self.cache.put(&key, &generated.bytes);
        }

        Ok(generated)
    }
}

/// The extension and identity of a plain file with a known extension. `None` for a folder (its
/// cover depends on its contents), another kind of file, or a failed request.
async fn plain_file(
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

/// Which `fm-metadata` generator [`read_source_bytes`] resolved for a
/// location, so the caller knows which decoder to run on a background
/// thread once the bytes (and any cache lookup) are in hand.
enum SourceKind {
    Image,
    Video,
    Pdf,
    Raw,
    Heif,
    Psd,
    Svg,
}

/// Reads the raw source bytes to thumbnail: direct bytes for a supported
/// image, video or PDF extension, or the first page of a `.cbz`/`.cbr`
/// comic archive (itself an image once extracted).
async fn read_source_bytes(
    providers: &ProviderRegistry,
    location: &Location,
    size: ThumbnailSize,
    limit: u64,
) -> Result<(Vec<u8>, SourceKind), ApplicationError> {
    refuse_online_only(providers, location).await?;
    let name = location
        .name()
        .map_err(|_| map_thumbnail_error(ThumbnailError::UnsupportedFormat))?;
    let extension = extension_of(&name);
    let known_file = extension.as_deref().is_some_and(is_known_file_extension);

    // A known file extension is taken at its word, which saves one `inspect` round trip per tile
    // on remote providers; anything else might be a folder (`Vol. 1`), so ask.
    if !known_file && is_directory(providers, location).await {
        let cover = tokio::time::timeout(PROBE_TIMEOUT, read_folder_cover(providers, location))
            .await
            .map_err(|_| map_thumbnail_error(ThumbnailError::UnsupportedFormat))??;
        return Ok((cover, SourceKind::Image));
    }
    let extension =
        extension.ok_or_else(|| map_thumbnail_error(ThumbnailError::UnsupportedFormat))?;

    if is_supported_image_extension(&extension) {
        // A provider that serves reduced copies (OneDrive) saves downloading the whole photo for
        // one tile (task 0424); it still goes through the same decode, cache and re-encode below.
        if let Some(preview) = crate::media::preview::provider_preview(
            providers,
            location,
            size.max_dimension(),
            &CancellationToken::new(),
        )
        .await?
        {
            return Ok((preview.bytes, SourceKind::Image));
        }
        Ok((
            read_whole_file_within(providers, location, limit).await?,
            SourceKind::Image,
        ))
    } else if extension.eq_ignore_ascii_case("cbz") || extension.eq_ignore_ascii_case("cbr") {
        Ok((
            read_first_comic_page(providers, location).await?,
            SourceKind::Image,
        ))
    } else if is_supported_video_extension(&extension) {
        Ok((
            read_whole_file_within(providers, location, limit).await?,
            SourceKind::Video,
        ))
    } else if is_supported_pdf_extension(&extension) {
        Ok((
            read_whole_file_within(providers, location, limit).await?,
            SourceKind::Pdf,
        ))
    } else if is_supported_raw_preview_extension(&extension) {
        Ok((
            read_whole_file_within(providers, location, limit).await?,
            SourceKind::Raw,
        ))
    } else if is_supported_heif_extension(&extension) {
        Ok((
            read_whole_file_within(providers, location, limit).await?,
            SourceKind::Heif,
        ))
    } else if is_supported_psd_extension(&extension) {
        Ok((
            read_whole_file_within(providers, location, limit).await?,
            SourceKind::Psd,
        ))
    } else if is_supported_svg_extension(&extension) {
        Ok((
            read_whole_file_within(providers, location, limit.min(MAX_SVG_BYTES)).await?,
            SourceKind::Svg,
        ))
    } else if is_supported_audio_extension(&extension) {
        let picture = tokio::time::timeout(PROBE_TIMEOUT, read_audio_picture(providers, location))
            .await
            .map_err(|_| map_thumbnail_error(ThumbnailError::UnsupportedFormat))??
            .ok_or_else(|| map_thumbnail_error(ThumbnailError::UnsupportedFormat))?;
        Ok((picture, SourceKind::Image))
    } else {
        Err(map_thumbnail_error(ThumbnailError::UnsupportedFormat))
    }
}

/// Whether `extension` is one `read_source_bytes` handles as a file.
fn is_known_file_extension(extension: &str) -> bool {
    is_supported_image_extension(extension)
        || extension.eq_ignore_ascii_case("cbz")
        || extension.eq_ignore_ascii_case("cbr")
        || is_supported_video_extension(extension)
        || is_supported_pdf_extension(extension)
        || is_supported_raw_preview_extension(extension)
        || is_supported_heif_extension(extension)
        || is_supported_psd_extension(extension)
        || is_supported_svg_extension(extension)
        || is_platform_only_extension(extension)
        || is_supported_audio_extension(extension)
}

/// Whether `location` is a real directory. Symlinks are not followed (`inspect` reports the link
/// itself), and a provider that cannot inspect simply is not treated as a folder source.
async fn is_directory(providers: &ProviderRegistry, location: &Location) -> bool {
    let Ok(provider) = providers.resolve(location) else {
        return false;
    };
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    provider
        .inspect(&entry, CancellationToken::new())
        .await
        .is_ok_and(|summary| summary.kind == EntryKind::Directory)
}

/// Cover-art file names in priority order; the last one matches by prefix (`AlbumArtSmall.jpg`).
const COVER_STEMS: [&str; 4] = ["cover", "folder", "front", "album"];
const COVER_PREFIX: &str = "albumart";

/// Priority of `name` as a cover file: lower is better, `None` when it is not one.
fn cover_rank(name: &str) -> Option<usize> {
    let path = Path::new(name);
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    if !is_supported_image_extension(&extension) {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy().to_lowercase();
    COVER_STEMS
        .iter()
        .position(|candidate| *candidate == stem)
        .or_else(|| stem.starts_with(COVER_PREFIX).then_some(COVER_STEMS.len()))
}

/// Lists one bounded page of the folder and returns the best cover image's bytes.
async fn read_folder_cover(
    providers: &ProviderRegistry,
    folder: &Location,
) -> Result<Vec<u8>, ApplicationError> {
    let provider = providers.resolve(folder).map_err(ApplicationError::from)?;
    let mut entries = Vec::new();
    let mut continuation_token = None;
    loop {
        let page = provider
            .list(
                folder,
                ListOptions {
                    page_size: FOLDER_PROBE_PAGE_SIZE,
                    continuation_token: continuation_token.take(),
                },
                CancellationToken::new(),
            )
            .await
            .map_err(ApplicationError::from)?;
        entries.extend(page.entries);
        match page.continuation_token {
            Some(token) if page.has_more && entries.len() < FOLDER_PROBE_MAX_ENTRIES => {
                continuation_token = Some(token);
            }
            _ => break,
        }
    }
    let files: Vec<_> = entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .collect();
    if let Some(cover) = files
        .iter()
        .filter_map(|entry| cover_rank(&entry.name).map(|rank| (rank, entry)))
        .min_by_key(|(rank, entry)| (*rank, entry.name.to_lowercase()))
        .map(|(_, entry)| entry)
    {
        return read_whole_file(providers, &cover.location).await;
    }

    // No cover file: the first track (by name) that carries a picture of its own. Only the head
    // of each file is read, where tags live, and only a few tracks are tried.
    let mut tracks: Vec<_> = files
        .iter()
        .filter(|entry| {
            extension_of(&entry.name)
                .is_some_and(|extension| is_supported_audio_extension(&extension))
        })
        .collect();
    tracks.sort_by_key(|entry| entry.name.to_lowercase());
    for track in tracks.into_iter().take(MAX_TRACKS_PROBED) {
        if let Some(picture) = read_audio_picture(providers, &track.location).await? {
            return Ok(picture);
        }
    }
    Err(map_thumbnail_error(ThumbnailError::UnsupportedFormat))
}

/// The picture embedded in an audio file, reading only the head of the file where tags live.
async fn read_audio_picture(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<Option<Vec<u8>>, ApplicationError> {
    for limit in [AUDIO_PICTURE_PROBE_BYTES, AUDIO_PICTURE_RETRY_BYTES] {
        let head = read_file_prefix(providers, location, limit).await?;
        let cut_short = head.len() >= limit;
        let picture = tokio::task::spawn_blocking(move || read_embedded_picture(&head))
            .await
            .map_err(|_| ApplicationError::Internal)?;
        if picture.is_some() || !cut_short {
            return Ok(picture);
        }
    }
    Ok(None)
}

/// Reads at most `limit` leading bytes of a file; a longer file is cut, not rejected.
pub(super) async fn read_file_prefix(
    providers: &ProviderRegistry,
    location: &Location,
    limit: usize,
) -> Result<Vec<u8>, ApplicationError> {
    let provider = providers
        .resolve(location)
        .map_err(ApplicationError::from)?;
    provider
        .capabilities_for(location)
        .map_err(ApplicationError::from)?
        .require(ProviderCapabilities::READ)
        .map_err(ApplicationError::from)?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    let mut reader = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .map_err(ApplicationError::from)?;
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 64 * 1024];
    while bytes.len() < limit {
        let read = reader.read(&mut buffer).await.map_err(read_stream_error)?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..read.min(limit - bytes.len())]);
    }
    Ok(bytes)
}

fn extension_of(name: &str) -> Option<String> {
    Path::new(name)
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
}

/// Builds the `archive://` root location for a local `.cbz`/`.cbr` entry,
/// mirroring `archiveRootForEntry` in
/// `frontend/src/features/navigation/archive-location.ts` exactly (same
/// URI shape, same local-provider-only restriction - a non-local comic
/// archive isn't browsable as an archive today either).
fn archive_root_for(location: &Location) -> Option<Location> {
    if location.provider_id.as_str() != "local" {
        return None;
    }
    let stripped = location.uri.strip_prefix("file://")?;
    Location::parse(&format!("archive://{stripped}!/")).ok()
}

async fn read_first_comic_page(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<Vec<u8>, ApplicationError> {
    let archive_root = archive_root_for(location)
        .ok_or_else(|| map_thumbnail_error(ThumbnailError::UnsupportedFormat))?;
    let provider = providers
        .resolve(&archive_root)
        .map_err(ApplicationError::from)?;
    let cancellation = CancellationToken::new();
    let page = provider
        .list(
            &archive_root,
            ListOptions {
                page_size: 8192,
                continuation_token: None,
            },
            cancellation,
        )
        .await
        .map_err(ApplicationError::from)?;

    let mut pages: Vec<_> = page
        .entries
        .into_iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .filter(|entry| {
            entry
                .extension
                .as_deref()
                .is_some_and(is_supported_image_extension)
        })
        .collect();
    pages.sort_by(|left, right| left.name.cmp(&right.name));
    let first_page = pages
        .into_iter()
        .next()
        .ok_or_else(|| map_thumbnail_error(ThumbnailError::UnsupportedFormat))?;

    read_whole_file(providers, &first_page.location).await
}

/// A thumbnail never downloads a cloud placeholder: browsing an iCloud Drive or OneDrive photo
/// folder in grid view would otherwise fetch every picture in it. The tile keeps its icon.
async fn refuse_online_only(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<(), ApplicationError> {
    let provider = providers
        .resolve(location)
        .map_err(ApplicationError::from)?;
    if provider.is_online_only(location).await {
        return Err(map_thumbnail_error(ThumbnailError::UnsupportedFormat));
    }
    Ok(())
}

pub(crate) async fn read_whole_file(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<Vec<u8>, ApplicationError> {
    read_whole_file_within(providers, location, MAX_SOURCE_BYTES).await
}

/// [`read_whole_file`] with a size limit other than [`MAX_SOURCE_BYTES`].
async fn read_whole_file_within(
    providers: &ProviderRegistry,
    location: &Location,
    limit: u64,
) -> Result<Vec<u8>, ApplicationError> {
    refuse_online_only(providers, location).await?;
    let provider = providers
        .resolve(location)
        .map_err(ApplicationError::from)?;
    provider
        .capabilities_for(location)
        .map_err(ApplicationError::from)?
        .require(ProviderCapabilities::READ)
        .map_err(ApplicationError::from)?;

    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    let cancellation = CancellationToken::new();

    if let Ok(size) = provider.file_size(&entry, cancellation.clone()).await
        && size > limit
    {
        return Err(map_thumbnail_error(ThumbnailError::SourceTooLarge {
            size,
            limit,
        }));
    }

    let mut reader = provider
        .open_read(&entry, cancellation)
        .await
        .map_err(ApplicationError::from)?;
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer).await.map_err(read_stream_error)?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..read]);
        if bytes.len() as u64 > limit {
            return Err(map_thumbnail_error(ThumbnailError::SourceTooLarge {
                size: bytes.len() as u64,
                limit,
            }));
        }
    }
    Ok(bytes)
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
mod tests {
    use super::*;
    use fm_archive::ArchiveFileSystemProvider;
    use fm_vfs_local::LocalFileSystemProvider;
    use std::io::Cursor;
    use std::sync::Arc;

    fn providers() -> ProviderRegistry {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        providers.register(Arc::new(ArchiveFileSystemProvider::new()));
        providers
    }

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        // Opaque on purpose: a plain photo, not a transparent logo (which is kept as PNG).
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            width,
            height,
            image::Rgba([10, 200, 30, 255]),
        ));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode fixture png");
        bytes
    }

    fn location_for(path: &std::path::Path) -> Location {
        Location::from_native_path(path).expect("native path to location")
    }

    #[tokio::test]
    async fn a_photo_that_is_only_in_the_cloud_is_not_downloaded_for_a_thumbnail() {
        let dir = tempfile::tempdir().expect("temp dir");
        let photo = dir.path().join("photo.png");
        std::fs::write(&photo, png_bytes(200, 100)).expect("write fixture");
        let album = dir.path().join("album");
        std::fs::create_dir(&album).expect("album folder");
        std::fs::write(album.join("cover.png"), png_bytes(64, 64)).expect("write cover");
        let placeholders = Arc::new(
            crate::files::cloud_placeholder_test_provider::CloudPlaceholderProvider::default(),
        );
        let mut providers = ProviderRegistry::new();
        providers.register(placeholders.clone());

        // Formats read in parts must not fetch a placeholder either.
        let parts: Vec<_> = [
            "a.jpg", "b.mp4", "c.pdf", "d.dng", "e.heic", "f.docx", "g.psd",
        ]
        .map(|name| {
            let path = dir.path().join(name);
            std::fs::write(&path, png_bytes(64, 64)).expect("write fixture");
            location_for(&path)
        })
        .into();

        let service = ThumbnailService::new(dir.path().join("cache"));
        for location in [location_for(&photo), location_for(&album)]
            .into_iter()
            .chain(parts)
        {
            assert!(
                service
                    .thumbnail(&providers, &location, ThumbnailSize::Small)
                    .await
                    .is_err(),
                "no thumbnail for {location:?}"
            );
        }
        assert_eq!(placeholders.reads(), 0, "nothing was downloaded");
    }

    /// A platform generator that draws a green square for any file it is asked about.
    #[derive(Default)]
    struct DrawingPlatform {
        asked: std::sync::Mutex<Vec<String>>,
        failing: bool,
    }

    impl fm_platform::PlatformAdapter for DrawingPlatform {
        fn capabilities(&self) -> fm_platform::PlatformCapabilities {
            fm_platform::PlatformCapabilities::THUMBNAILS
        }

        fn thumbnail(
            &self,
            path: &std::path::Path,
            _max_size: u32,
        ) -> Result<Vec<u8>, fm_platform::PlatformError> {
            let name = path
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned();
            self.asked.lock().expect("lock").push(name);
            if self.failing {
                return Err(fm_platform::PlatformError::Io {
                    message: "no generator".to_owned(),
                });
            }
            Ok(png_bytes(512, 256))
        }
    }

    #[tokio::test]
    async fn the_platform_draws_local_files_of_formats_it_adds_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let platform = Arc::new(DrawingPlatform::default());
        let service =
            ThumbnailService::new(dir.path().join("cache")).with_platform(platform.clone());
        let names = [
            "a.docx", "b.mkv", "c.heic", "d.pdf", "e.cr3", "f.psd", "g.mov",
        ];
        for name in names {
            let path = dir.path().join(name);
            std::fs::write(&path, name).expect("write fixture");
            for _ in 0..2 {
                let tile = service
                    .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Small)
                    .await
                    .unwrap_or_else(|error| panic!("{name}: {error}"));
                let decoded = image::load_from_memory(&tile.bytes).expect("decode");
                assert_eq!((decoded.width(), decoded.height()), (64, 32), "{name}");
            }
        }
        assert_eq!(
            *platform.asked.lock().expect("lock"),
            names,
            "then the cache"
        );
    }

    #[tokio::test]
    async fn formats_decoded_here_do_not_ask_the_platform() {
        let dir = tempfile::tempdir().expect("temp dir");
        let platform = Arc::new(DrawingPlatform::default());
        let service =
            ThumbnailService::new(dir.path().join("cache")).with_platform(platform.clone());
        let path = dir.path().join("photo.png");
        std::fs::write(&path, png_bytes(100, 100)).expect("write fixture");
        service
            .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Small)
            .await
            .expect("thumbnail");
        assert!(platform.asked.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn without_a_platform_thumbnail_our_own_decoders_take_over() {
        let dir = tempfile::tempdir().expect("temp dir");
        let platform = Arc::new(DrawingPlatform {
            failing: true,
            ..DrawingPlatform::default()
        });
        let service = ThumbnailService::new(dir.path().join("cache")).with_platform(platform);
        let jpeg = {
            let mut bytes = Vec::new();
            image::DynamicImage::ImageRgb8(image::RgbImage::new(160, 120))
                .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
                .expect("encode");
            bytes
        };
        let mut tiff = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(160, 120))
            .write_to(&mut Cursor::new(&mut tiff), image::ImageFormat::Tiff)
            .expect("encode");
        let mut bmp = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(160, 120))
            .write_to(&mut Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .expect("encode");
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"/>"#.to_vec();
        for (name, bytes) in [
            ("plain.tif", tiff),
            ("picture.bmp", bmp),
            ("drawing.svg", svg),
            (
                "design.psd",
                fm_metadata::psd_for_tests(160, 120, [1, 2, 3], true),
            ),
            (
                "photo.heic",
                fm_metadata::heif_with_jpeg_for_tests(&jpeg, true, 0),
            ),
            (
                "photo.avif",
                fm_metadata::heif_with_jpeg_for_tests(&jpeg, false, 0),
            ),
            (
                "raw.cr3",
                fm_metadata::cr3_with_preview_for_tests(&jpeg, &jpeg, 1),
            ),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).expect("write fixture");
            let tile = service
                .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Small)
                .await
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let decoded = image::load_from_memory(&tile.bytes).expect("decode");
            assert_eq!((decoded.width(), decoded.height()), (64, 48), "{name}");
        }
    }

    #[tokio::test]
    async fn a_format_nothing_can_draw_keeps_its_icon() {
        let dir = tempfile::tempdir().expect("temp dir");
        let service = ThumbnailService::new(dir.path().join("cache"));
        for name in [
            "a.docx", "b.xlsx", "c.pptx", "d.mkv", "e.webm", "f.avi", "g.heic", "h.avif",
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, name).expect("write fixture");
            let error = service
                .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Medium)
                .await
                .expect_err(name);
            assert!(
                matches!(error, ApplicationError::NotFound),
                "{name}: {error}"
            );
        }
    }

    #[tokio::test]
    async fn generates_a_thumbnail_for_a_plain_image_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("photo.png");
        std::fs::write(&target, png_bytes(200, 100)).expect("write fixture");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let thumbnail = service
            .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
            .await
            .expect("thumbnail must succeed");

        assert_eq!(thumbnail.content_type, "image/jpeg");
        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
        assert!(decoded.width() <= ThumbnailSize::Small.max_dimension());
    }

    #[tokio::test]
    async fn a_stale_jpeg_cached_before_transparency_support_is_not_served() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("logo.png");
        let mut logo = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
        for x in 20..44 {
            for y in 20..44 {
                logo.put_pixel(x, y, image::Rgba([250, 0, 0, 255]));
            }
        }
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(logo)
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode fixture png");
        std::fs::write(&target, &bytes).expect("write fixture");

        // What an older build left behind: a JPEG under the content-and-size-only key.
        let cache_directory = dir.path().join("cache");
        std::fs::create_dir_all(&cache_directory).expect("cache dir");
        let old_key = ThumbnailCache::cache_key(&bytes, ThumbnailSize::Small);
        std::fs::write(
            cache_directory.join(format!("{old_key}.jpg")),
            b"stale jpeg",
        )
        .expect("write stale entry");

        let service = ThumbnailService::new(cache_directory);
        let thumbnail = service
            .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
            .await
            .expect("thumbnail");

        assert_eq!(thumbnail.content_type, "image/png");
        assert_ne!(thumbnail.bytes, b"stale jpeg");
        // And a repeat request serves the new PNG from the cache with the right content type.
        let again = service
            .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
            .await
            .expect("cached thumbnail");
        assert_eq!(again.content_type, "image/png");
        assert_eq!(again.bytes, thumbnail.bytes);
    }

    #[tokio::test]
    async fn a_photo_over_the_size_cap_gets_its_tile_from_the_embedded_preview() {
        let dir = tempfile::tempdir().expect("dir");
        let encode = |width: u32, height: u32, rgb: [u8; 3]| {
            let mut bytes = Vec::new();
            image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                width,
                height,
                image::Rgb(rgb),
            ))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .expect("encode");
            bytes
        };
        let file = fm_metadata::jpeg_with_embedded_preview_for_tests(
            &encode(640, 480, [0, 0, 255]),
            &encode(160, 120, [255, 0, 0]),
        );
        let path = dir.path().join("big.jpg");
        std::fs::write(&path, &file).expect("write");
        // Padded past the 25 MB cap: only a range read of the start can serve this.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open")
            .set_len(MAX_SOURCE_BYTES + 1)
            .expect("pad");
        let service = ThumbnailService::new(dir.path().join("cache"));

        let thumbnail = service
            .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Small)
            .await
            .expect("a thumbnail");

        let image = image::load_from_memory(&thumbnail.bytes)
            .expect("decode")
            .to_rgb8();
        let pixel = image.get_pixel(image.width() / 2, image.height() / 2);
        assert!(
            pixel.0[0] > 200 && pixel.0[2] < 60,
            "the red embedded preview"
        );
    }

    #[tokio::test]
    async fn the_source_limit_is_a_setting_and_clearing_the_cache_empties_it() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("photo.png");
        std::fs::write(&path, png_bytes(300, 200)).expect("write");
        let service = ThumbnailService::new(dir.path().join("cache"));
        let providers = providers();

        // One MiB is plenty for this file; the setting is in whole MiB with a floor of one.
        service.configure(0, 1024);
        service
            .thumbnail(&providers, &location_for(&path), ThumbnailSize::Small)
            .await
            .expect("a thumbnail");
        let cached = std::fs::read_dir(dir.path().join("cache"))
            .expect("cache directory")
            .count();
        assert_eq!(cached, 1);

        assert!(service.clear_cache() > 0);

        assert_eq!(
            std::fs::read_dir(dir.path().join("cache"))
                .expect("cache directory")
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn a_second_request_for_the_same_file_hits_the_disk_cache() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("photo.png");
        std::fs::write(&target, png_bytes(64, 64)).expect("write fixture");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let location = location_for(&target);
        let first = service
            .thumbnail(&providers(), &location, ThumbnailSize::Medium)
            .await
            .expect("first generation");
        let second = service
            .thumbnail(&providers(), &location, ThumbnailSize::Medium)
            .await
            .expect("second, cached, generation");

        assert_eq!(first.bytes, second.bytes);
    }

    /// Task 0500: a hit is decided from the file's size and modification time, before any of its
    /// bytes are read. The file is replaced by garbage of the same length with its old time: a
    /// request that read it would fail to decode, one that does not returns the cached tile.
    #[tokio::test]
    async fn a_cache_hit_reads_no_source_bytes_and_a_new_time_misses() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("photo.png");
        let original = png_bytes(64, 64);
        std::fs::write(&target, &original).expect("write fixture");
        let time =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        let set_time = |time| {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&target)
                .and_then(|file| file.set_modified(time))
                .expect("set mtime");
        };
        set_time(time);
        let service = ThumbnailService::new(dir.path().join("cache"));
        let location = location_for(&target);
        let first = service
            .thumbnail(&providers(), &location, ThumbnailSize::Small)
            .await
            .expect("first");

        std::fs::write(&target, vec![0_u8; original.len()]).expect("replace");
        set_time(time);
        let hit = service
            .thumbnail(&providers(), &location, ThumbnailSize::Small)
            .await
            .expect("served from the cache without reading the file");
        assert_eq!(hit.bytes, first.bytes);

        set_time(time + std::time::Duration::from_secs(5));
        let miss = service
            .thumbnail(&providers(), &location, ThumbnailSize::Small)
            .await;
        assert_eq!(miss.unwrap_err(), ApplicationError::NotFound);
    }

    #[tokio::test]
    async fn a_changed_file_produces_a_different_thumbnail_not_the_stale_cached_one() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("photo.png");
        std::fs::write(&target, png_bytes(64, 64)).expect("write fixture");
        let service = ThumbnailService::new(dir.path().join("cache"));
        let location = location_for(&target);
        let before = service
            .thumbnail(&providers(), &location, ThumbnailSize::Small)
            .await
            .expect("thumbnail before change");

        std::fs::write(&target, png_bytes(64, 32))
            .expect("overwrite fixture with different content");
        let after = service
            .thumbnail(&providers(), &location, ThumbnailSize::Small)
            .await
            .expect("thumbnail after change");

        let decoded_after = image::load_from_memory(&after.bytes).expect("decode after");
        assert_ne!(before.bytes, after.bytes);
        assert_eq!(decoded_after.width(), decoded_after.height() * 2);
    }

    #[tokio::test]
    async fn a_folder_with_a_cover_file_is_thumbnailed_from_that_cover() {
        let dir = tempfile::tempdir().expect("temp dir");
        let album = dir.path().join("Abattoir Blues");
        std::fs::create_dir(&album).expect("album dir");
        std::fs::write(album.join("01 track.txt"), b"not art").expect("write decoy");
        std::fs::write(album.join("Cover.PNG"), png_bytes(80, 40)).expect("write cover");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let thumbnail = service
            .thumbnail(&providers(), &location_for(&album), ThumbnailSize::Small)
            .await
            .expect("folder thumbnail must succeed");

        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
        assert_eq!(decoded.width(), decoded.height() * 2);
    }

    /// A silent 8 kHz WAV with `picture` embedded in an ID3v2 tag.
    fn wav_with_cover(picture: Vec<u8>) -> Vec<u8> {
        use lofty::config::WriteOptions;
        use lofty::picture::{MimeType, Picture, PictureType};
        use lofty::tag::{Tag, TagExt, TagType};

        let samples = 8000_u32;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + samples).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        for field in [16_u32, 0x0001_0001, 8000, 8000, 0x0008_0001] {
            wav.extend_from_slice(&field.to_le_bytes());
        }
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&samples.to_le_bytes());
        wav.extend(std::iter::repeat_n(128_u8, samples as usize));

        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("fixture.wav");
        std::fs::write(&path, wav).expect("write wav");
        let mut tag = Tag::new(TagType::Id3v2);
        tag.push_picture(
            Picture::unchecked(picture)
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
        tag.save_to_path(&path, WriteOptions::default())
            .expect("write tag");
        std::fs::read(&path).expect("read back fixture")
    }

    #[tokio::test]
    async fn a_folder_without_a_cover_file_uses_the_picture_embedded_in_its_first_track() {
        let dir = tempfile::tempdir().expect("temp dir");
        let album = dir.path().join("Murder Ballads");
        std::fs::create_dir(&album).expect("album dir");
        std::fs::write(
            album.join("01 intro.wav"),
            wav_with_cover(png_bytes(80, 40)),
        )
        .expect("write track");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let thumbnail = service
            .thumbnail(&providers(), &location_for(&album), ThumbnailSize::Small)
            .await
            .expect("embedded cover must be used");

        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
        assert_eq!(decoded.width(), decoded.height() * 2);
    }

    #[tokio::test]
    async fn an_audio_file_is_thumbnailed_from_its_embedded_picture() {
        let dir = tempfile::tempdir().expect("temp dir");
        let track = dir.path().join("song.wav");
        std::fs::write(&track, wav_with_cover(png_bytes(40, 80))).expect("write track");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let thumbnail = service
            .thumbnail(&providers(), &location_for(&track), ThumbnailSize::Small)
            .await
            .expect("embedded cover must be used");

        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
        assert_eq!(decoded.height(), decoded.width() * 2);
    }

    #[tokio::test]
    async fn a_picture_larger_than_the_first_read_is_still_found() {
        // Incompressible noise keeps the PNG above the 4 MiB first read.
        let mut noise = image::RgbImage::new(1300, 1100);
        let mut state = 0x2545_f491_u32;
        for pixel in noise.pixels_mut() {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *pixel = image::Rgb([state as u8, (state >> 8) as u8, (state >> 16) as u8]);
        }
        let mut picture = Vec::new();
        image::DynamicImage::ImageRgb8(noise)
            .write_to(&mut Cursor::new(&mut picture), image::ImageFormat::Png)
            .expect("encode noise png");
        assert!(picture.len() > AUDIO_PICTURE_PROBE_BYTES);

        let dir = tempfile::tempdir().expect("temp dir");
        let track = dir.path().join("big.wav");
        std::fs::write(&track, wav_with_cover(picture)).expect("write track");

        let service = ThumbnailService::new(dir.path().join("cache"));
        service
            .thumbnail(&providers(), &location_for(&track), ThumbnailSize::Small)
            .await
            .expect("a large embedded picture must be found");
    }

    #[tokio::test]
    async fn a_cover_file_beats_a_picture_embedded_in_a_track_and_names_follow_priority() {
        let dir = tempfile::tempdir().expect("temp dir");
        let album = dir.path().join("Album");
        std::fs::create_dir(&album).expect("album dir");
        std::fs::write(album.join("01.wav"), wav_with_cover(png_bytes(20, 20))).expect("track");
        std::fs::write(album.join("folder.png"), png_bytes(20, 40)).expect("folder art");
        std::fs::write(album.join("cover.png"), png_bytes(80, 20)).expect("cover art");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let thumbnail = service
            .thumbnail(&providers(), &location_for(&album), ThumbnailSize::Small)
            .await
            .expect("folder thumbnail");

        // cover.png (4:1) wins over folder.png (1:2) and the embedded square picture.
        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
        assert_eq!(decoded.width(), decoded.height() * 4);
    }

    #[tokio::test]
    async fn a_folder_without_any_artwork_is_not_found() {
        let dir = tempfile::tempdir().expect("temp dir");
        let folder = dir.path().join("Documents");
        std::fs::create_dir(&folder).expect("dir");
        std::fs::write(folder.join("notes.txt"), b"text").expect("file");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let error = service
            .thumbnail(&providers(), &location_for(&folder), ThumbnailSize::Small)
            .await
            .unwrap_err();

        assert_eq!(error, ApplicationError::NotFound);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_symlinked_folder_is_not_probed_for_a_cover() {
        let dir = tempfile::tempdir().expect("temp dir");
        let real = dir.path().join("real");
        std::fs::create_dir(&real).expect("real dir");
        std::fs::write(real.join("cover.png"), png_bytes(40, 40)).expect("cover");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let error = service
            .thumbnail(&providers(), &location_for(&link), ThumbnailSize::Small)
            .await
            .unwrap_err();

        assert_eq!(error, ApplicationError::NotFound);
    }

    #[tokio::test]
    async fn rejects_an_unsupported_extension_as_not_found() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("notes.txt");
        std::fs::write(&target, b"just text").expect("write fixture");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let error = service
            .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
            .await
            .unwrap_err();

        assert_eq!(error, ApplicationError::NotFound);
    }

    #[tokio::test]
    async fn generates_a_thumbnail_from_the_first_page_of_a_cbz_archive() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = dir.path().join("issue.cbz");
        let file = std::fs::File::create(&archive_path).expect("create cbz");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("002.png", zip::write::SimpleFileOptions::default())
            .expect("start second page");
        std::io::Write::write_all(&mut writer, &png_bytes(40, 40)).expect("write second page");
        writer
            .start_file("001.png", zip::write::SimpleFileOptions::default())
            .expect("start first page");
        std::io::Write::write_all(&mut writer, &png_bytes(80, 40)).expect("write first page");
        writer.finish().expect("finish cbz");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let thumbnail = service
            .thumbnail(
                &providers(),
                &location_for(&archive_path),
                ThumbnailSize::Small,
            )
            .await
            .expect("cbz thumbnail must succeed");

        // "001.png" sorts before "002.png": the thumbnail must be the 80x40
        // first page, not the 40x40 second page.
        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
        assert_eq!(decoded.width(), decoded.height() * 2);
    }

    #[tokio::test]
    async fn rejects_an_empty_cbz_archive_as_not_found() {
        let dir = tempfile::tempdir().expect("temp dir");
        let archive_path = dir.path().join("empty.cbz");
        let file = std::fs::File::create(&archive_path).expect("create cbz");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .expect("start non-image entry");
        std::io::Write::write_all(&mut writer, b"no pages here").expect("write entry");
        writer.finish().expect("finish cbz");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let error = service
            .thumbnail(
                &providers(),
                &location_for(&archive_path),
                ThumbnailSize::Small,
            )
            .await
            .unwrap_err();

        assert_eq!(error, ApplicationError::NotFound);
    }

    #[tokio::test]
    async fn rejects_a_source_file_over_the_size_budget_without_decoding_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("huge.png");
        std::fs::File::create(&target)
            .expect("create fixture")
            .set_len(MAX_SOURCE_BYTES + 1)
            .expect("size fixture");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let error = service
            .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
            .await
            .unwrap_err();

        assert_eq!(error, ApplicationError::NotFound);
    }

    /// Strips a NAL unit's Annex-B start code (openh264's own `nal_unit()`
    /// includes it as part of the slice) - same helper `fm-metadata`'s own
    /// video fixture builder uses.
    fn strip_start_code(nal: &[u8]) -> &[u8] {
        if let Some(stripped) = nal.strip_prefix(&[0, 0, 0, 1]) {
            stripped
        } else if let Some(stripped) = nal.strip_prefix(&[0, 0, 1]) {
            stripped
        } else {
            nal
        }
    }

    /// Encodes and muxes a minimal-but-real single-keyframe MP4, exercising
    /// the extension-dispatch path (not just `fm-metadata`'s decoder
    /// directly) end to end.
    fn mp4_bytes(width: u32, height: u32) -> Vec<u8> {
        use openh264::encoder::Encoder;
        use openh264::formats::YUVBuffer;

        let mut encoder = Encoder::new().expect("create encoder");
        let yuv = YUVBuffer::new(width as usize, height as usize);
        let bitstream = encoder.encode(&yuv).expect("encode frame");

        let mut sps = Vec::new();
        let mut pps = Vec::new();
        let mut slice_nals: Vec<Vec<u8>> = Vec::new();
        for layer_index in 0..bitstream.num_layers() {
            let layer = bitstream.layer(layer_index).expect("layer must exist");
            for nal_index in 0..layer.nal_count() {
                let nal = strip_start_code(layer.nal_unit(nal_index).expect("nal must exist"));
                match nal[0] & 0x1F {
                    7 => sps = nal.to_vec(),
                    8 => pps = nal.to_vec(),
                    _ => slice_nals.push(nal.to_vec()),
                }
            }
        }

        let avc_config = mp4::AvcConfig {
            width: width as u16,
            height: height as u16,
            seq_param_set: sps,
            pic_param_set: pps,
        };
        let mut sample_bytes = Vec::new();
        for nal in &slice_nals {
            sample_bytes.extend_from_slice(&(nal.len() as u32).to_be_bytes());
            sample_bytes.extend_from_slice(nal);
        }

        let mut out = Cursor::new(Vec::new());
        let config = mp4::Mp4Config {
            major_brand: str::parse("isom").expect("valid brand"),
            minor_version: 0,
            compatible_brands: vec![str::parse("isom").expect("valid brand")],
            timescale: 1000,
        };
        let mut writer = mp4::Mp4Writer::write_start(&mut out, &config).expect("write start");
        writer
            .add_track(&mp4::TrackConfig::from(avc_config))
            .expect("add track");
        writer
            .write_sample(
                1,
                &mp4::Mp4Sample {
                    start_time: 0,
                    duration: 1000,
                    rendering_offset: 0,
                    is_sync: true,
                    bytes: sample_bytes.into(),
                },
            )
            .expect("write sample");
        writer.write_end().expect("write end");
        out.into_inner()
    }

    #[tokio::test]
    async fn generates_a_thumbnail_for_an_mp4_video_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("clip.mp4");
        std::fs::write(&target, mp4_bytes(64, 64)).expect("write fixture");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let thumbnail = service
            .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
            .await
            .expect("thumbnail must succeed");

        assert_eq!(thumbnail.content_type, "image/jpeg");
        image::load_from_memory(&thumbnail.bytes).expect("decode result");
    }

    /// Builds a minimal single-page PDF with one DCTDecode (JPEG) embedded
    /// image, using `lopdf`'s own writer - same technique `fm-metadata`'s
    /// own PDF fixture builder uses.
    fn pdf_bytes(width: u32, height: u32) -> Vec<u8> {
        use lopdf::{Dictionary, Document, Object, Stream, dictionary};

        let jpeg = png_bytes(width, height);
        let jpeg = {
            let decoded = image::load_from_memory(&jpeg).expect("decode fixture png");
            let mut out = Vec::new();
            decoded
                .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
                .expect("encode fixture jpeg");
            out
        };

        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let image_dict: Dictionary = dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => i64::from(width),
            "Height" => i64::from(height),
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
            "Filter" => "DCTDecode",
        };
        let image_id = doc.add_object(Object::Stream(Stream::new(image_dict, jpeg)));
        let resources_id = doc.add_object(dictionary! {
            "XObject" => dictionary! { "Im1" => image_id },
        });
        let content_id = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);

        let mut buffer = Vec::new();
        doc.save_to(&mut buffer).expect("save fixture pdf");
        buffer
    }

    #[tokio::test]
    async fn generates_a_thumbnail_for_a_pdf_with_an_embedded_image() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("scan.pdf");
        std::fs::write(&target, pdf_bytes(120, 60)).expect("write fixture");

        let service = ThumbnailService::new(dir.path().join("cache"));
        let thumbnail = service
            .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Medium)
            .await
            .expect("thumbnail must succeed");

        assert_eq!(thumbnail.content_type, "image/jpeg");
        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
        assert_eq!(decoded.width(), decoded.height() * 2);
    }

    const MIB: u64 = 1024 * 1024;

    fn counting() -> (
        Arc<crate::media::thumbnail_test_provider::CountingProvider>,
        ProviderRegistry,
    ) {
        let provider = Arc::new(crate::media::thumbnail_test_provider::CountingProvider::default());
        let mut providers = ProviderRegistry::new();
        providers.register(provider.clone());
        (provider, providers)
    }

    /// The `(offset, size)` of a top-level MP4 box.
    fn mp4_box(bytes: &[u8], name: &[u8; 4]) -> (usize, usize) {
        let mut at = 0;
        loop {
            let size = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("size")) as usize;
            if &bytes[at + 4..at + 8] == name {
                return (at, size);
            }
            at += size.max(8);
        }
    }

    /// Writes [`mp4_bytes`] (`moov` at the end) as a "faststart" file (`moov` before the media) whose `mdat` claims
    /// `media_length` bytes; the file is extended sparsely to match.
    fn write_faststart_mp4(path: &std::path::Path, media_length: u32) {
        let bytes = mp4_bytes(64, 64);
        let (ftyp_at, ftyp_size) = mp4_box(&bytes, b"ftyp");
        let (moov_at, moov_size) = mp4_box(&bytes, b"moov");
        let (mdat_at, mdat_size) = mp4_box(&bytes, b"mdat");
        let mut moov = bytes[moov_at..moov_at + moov_size].to_vec();
        let new_mdat_at = ftyp_size + moov_size;
        let table = moov
            .windows(4)
            .position(|window| window == b"stco")
            .expect("chunk offsets");
        let count = u32::from_be_bytes(moov[table + 8..table + 12].try_into().expect("count"));
        for index in 0..count as usize {
            let at = table + 12 + index * 4;
            let old = u32::from_be_bytes(moov[at..at + 4].try_into().expect("offset")) as usize;
            let new = (old - mdat_at + new_mdat_at) as u32;
            moov[at..at + 4].copy_from_slice(&new.to_be_bytes());
        }
        let mut file = bytes[ftyp_at..ftyp_at + ftyp_size].to_vec();
        file.extend_from_slice(&moov);
        file.extend_from_slice(&media_length.to_be_bytes());
        file.extend_from_slice(&bytes[mdat_at + 4..mdat_at + mdat_size]);
        std::fs::write(path, &file).expect("write mp4");
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|file| file.set_len(new_mdat_at as u64 + u64::from(media_length)))
            .expect("extend");
    }

    #[tokio::test]
    async fn a_second_request_reads_no_bytes_and_a_new_revision_reads_again() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("photo.png");
        std::fs::write(&path, png_bytes(200, 100)).expect("write");
        let (provider, providers) = counting();
        let service = ThumbnailService::new(dir.path().join("cache"));
        let location = location_for(&path);
        let request = || service.thumbnail(&providers, &location, ThumbnailSize::Small);

        request().await.expect("first");
        assert!(provider.take_bytes() > 0);
        request().await.expect("second");
        assert_eq!(provider.take_bytes(), 0);

        *provider.revision.lock().expect("revision") = Some("v2".to_owned());
        request().await.expect("third");
        assert!(provider.take_bytes() > 0);
    }

    #[tokio::test]
    async fn a_two_gigabyte_video_reads_only_its_index_and_one_keyframe() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("long.mp4");
        write_faststart_mp4(&path, 2 * 1024 * 1024 * 1024);
        let (provider, providers) = counting();
        let service = ThumbnailService::new(dir.path().join("cache"));

        let thumbnail = service
            .thumbnail(&providers, &location_for(&path), ThumbnailSize::Small)
            .await
            .expect("a thumbnail");

        image::load_from_memory(&thumbnail.bytes).expect("decode");
        let read = provider.take_bytes();
        assert!(read > 0 && read < 5 * MIB, "read {read} bytes");
    }

    #[tokio::test]
    async fn a_video_with_its_index_at_the_end_is_read_in_parts_too() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("camera.mov");
        // Grow the media box of the writer's own layout, so `moov` stays behind it.
        let bytes = mp4_bytes(64, 64);
        let (mdat_at, mdat_size) = mp4_box(&bytes, b"mdat");
        let padding = 32 * MIB as usize;
        let mut file = bytes[..mdat_at + mdat_size].to_vec();
        file[mdat_at..mdat_at + 4].copy_from_slice(&((mdat_size + padding) as u32).to_be_bytes());
        file.resize(file.len() + padding, 0);
        file.extend_from_slice(&bytes[mdat_at + mdat_size..]);
        std::fs::write(&path, file).expect("write");
        let (provider, providers) = counting();
        let service = ThumbnailService::new(dir.path().join("cache"));

        service
            .thumbnail(&providers, &location_for(&path), ThumbnailSize::Small)
            .await
            .expect("a thumbnail");

        let read = provider.take_bytes();
        assert!(read < 5 * MIB, "read {read} bytes");
    }

    #[tokio::test]
    async fn a_raw_photo_and_a_scanned_pdf_over_the_cap_are_read_in_parts() {
        let dir = tempfile::tempdir().expect("dir");
        let jpeg = {
            let mut bytes = Vec::new();
            image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
                320,
                240,
                image::Rgb([0, 200, 0]),
            ))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .expect("encode");
            bytes
        };
        let raw = dir.path().join("shot.dng");
        std::fs::write(
            &raw,
            fm_metadata::tiff_with_previews_for_tests(&jpeg, &jpeg, 1),
        )
        .expect("write");
        std::fs::OpenOptions::new()
            .write(true)
            .open(&raw)
            .and_then(|file| file.set_len(MAX_SOURCE_BYTES + MIB))
            .expect("pad");
        let pdf = dir.path().join("scan.pdf");
        std::fs::write(&pdf, scanned_pdf(&jpeg, MAX_SOURCE_BYTES as usize)).expect("write");
        let (provider, providers) = counting();
        let service = ThumbnailService::new(dir.path().join("cache"));

        for path in [&raw, &pdf] {
            service
                .thumbnail(&providers, &location_for(path), ThumbnailSize::Medium)
                .await
                .expect("a thumbnail");
            let read = provider.take_bytes();
            assert!(read > 0 && read < 5 * MIB, "{path:?}: read {read} bytes");
        }
    }

    /// A one-page scan followed by `padding` bytes that the first page does not use.
    fn scanned_pdf(jpeg: &[u8], padding: usize) -> Vec<u8> {
        use lopdf::{Document, Object, Stream, dictionary};
        let mut doc = Document::with_version("1.5");
        let pages = doc.new_object_id();
        let image = doc.add_object(Object::Stream(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 320, "Height" => 240,
                "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode",
            },
            jpeg.to_vec(),
        )));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im1" => image } },
        });
        doc.add_object(Stream::new(dictionary! {}, vec![b'x'; padding]));
        doc.objects.insert(
            pages,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).expect("save");
        bytes
    }

    #[tokio::test]
    async fn without_random_access_small_files_are_read_whole_and_large_ones_are_left() {
        let dir = tempfile::tempdir().expect("dir");
        let small = dir.path().join("clip.mp4");
        std::fs::write(&small, mp4_bytes(64, 64)).expect("write");
        let large = dir.path().join("long.mp4");
        write_faststart_mp4(&large, 64 * 1024 * 1024);
        let (provider, providers) = counting();
        provider
            .no_random_access
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let service = ThumbnailService::new(dir.path().join("cache"));

        service
            .thumbnail(&providers, &location_for(&small), ThumbnailSize::Small)
            .await
            .expect("read whole");
        provider.take_bytes();
        let refused = service
            .thumbnail(&providers, &location_for(&large), ThumbnailSize::Small)
            .await;

        assert_eq!(refused.unwrap_err(), ApplicationError::NotFound);
        assert_eq!(provider.take_bytes(), 0);
    }

    #[tokio::test]
    async fn dropping_requests_frees_their_slots() {
        let dir = tempfile::tempdir().expect("dir");
        let (provider, providers) = counting();
        provider
            .stall
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let service = ThumbnailService::new(dir.path().join("cache"));
        let videos: Vec<_> = (0..MAX_CONCURRENT_GENERATIONS)
            .map(|index| {
                let path = dir.path().join(format!("{index}.mp4"));
                std::fs::write(&path, mp4_bytes(64, 64)).expect("write");
                location_for(&path)
            })
            .collect();
        let photo = dir.path().join("photo.png");
        std::fs::write(&photo, png_bytes(64, 64)).expect("write");

        // Every slot is taken by a request that never gets its bytes; the caller then gives up.
        let stalled = futures::future::join_all(
            videos
                .iter()
                .map(|video| service.thumbnail(&providers, video, ThumbnailSize::Small)),
        );
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(200), stalled)
                .await
                .is_err()
        );

        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            service.thumbnail(&providers, &location_for(&photo), ThumbnailSize::Small),
        )
        .await
        .expect("a slot is free again")
        .expect("a thumbnail");
    }
}
