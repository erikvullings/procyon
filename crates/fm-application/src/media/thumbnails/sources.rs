//! What a thumbnail is made from when the whole source is needed: which file to read (the file
//! itself, a folder's cover, a comic's first page, a track's picture) and the bounded reads.

use std::path::Path;

use fm_domain::{EntryId, EntryKind, Location};
use fm_metadata::{
    MAX_SOURCE_BYTES, MAX_SVG_BYTES, ThumbnailError, ThumbnailSize, is_supported_audio_extension,
    is_supported_heif_extension, is_supported_image_extension, is_supported_pdf_extension,
    is_supported_psd_extension, is_supported_raw_preview_extension, is_supported_svg_extension,
    is_supported_video_extension, read_embedded_picture,
};
use fm_vfs::{EntryRef, ListOptions, ProviderCapabilities, ProviderRegistry};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use super::{is_platform_only_extension, map_thumbnail_error};
use crate::error::ApplicationError;
use crate::files::file_editor::read_stream_error;

/// Entries read per listing page, and in total, when looking for a folder's cover, so a huge
/// directory is never walked just to draw one tile.
const FOLDER_PROBE_PAGE_SIZE: usize = 512;
const FOLDER_PROBE_MAX_ENTRIES: usize = 2048;

/// Longest a folder or audio probe may take; a slow remote listing gives up (icon fallback)
/// instead of holding one of the few generation slots.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Leading bytes read from an audio file when looking for its embedded picture.
pub(super) const AUDIO_PICTURE_PROBE_BYTES: usize = 4 * 1024 * 1024;

/// Second, larger read tried only when the first found no picture and was cut short, because a
/// tag with big artwork can run past the first read.
const AUDIO_PICTURE_RETRY_BYTES: usize = 16 * 1024 * 1024;

/// Tracks of one folder tried for an embedded picture before giving up.
const MAX_TRACKS_PROBED: usize = 3;

/// Which `fm-metadata` generator [`read_source_bytes`] resolved for a
/// location, so the caller knows which decoder to run on a background
/// thread once the bytes (and any cache lookup) are in hand.
pub(super) enum SourceKind {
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
pub(super) async fn read_source_bytes(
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
pub(super) fn is_known_file_extension(extension: &str) -> bool {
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
        if refuse_online_only(providers, &track.location)
            .await
            .is_err()
        {
            continue;
        }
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
            // A tag reader that panicked on a hostile file found nothing.
            .unwrap_or_default();
        if picture.is_some() || !cut_short {
            return Ok(picture);
        }
    }
    Ok(None)
}

/// Reads at most `limit` leading bytes of a file; a longer file is cut, not rejected.
pub(in crate::media) async fn read_file_prefix(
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

pub(super) fn extension_of(name: &str) -> Option<String> {
    Path::new(name)
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
}

/// The `archive://` root of a `.cbz`/`.cbr` file, as `archiveRootForEntry` in the frontend: a
/// local file, or one on a server, which is read in ranges. A comic inside another archive or a
/// vault gets no thumbnail (the latter would leave a copy of its cover in the cache).
fn archive_root_for(location: &Location) -> Option<Location> {
    match location.provider_id.as_str() {
        "local" => {
            let stripped = location.uri.strip_prefix("file://")?;
            Location::parse(&format!("archive://{stripped}!/")).ok()
        }
        "sftp" | "ftp" | "ftps" | "onedrive" | "webdav" | "s3" => {
            Some(fm_archive::remote_archive_root(location))
        }
        _ => None,
    }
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
pub(in crate::media) async fn refuse_online_only(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<(), ApplicationError> {
    let provider = providers
        .resolve(location)
        .map_err(ApplicationError::from)?;
    let mut online_only = provider.is_online_only(location).await;
    // Reading a link reads its target, which the provider judges without following.
    if !online_only
        && location.provider_id.as_str() == "local"
        && let Ok(path) = location.to_native_path()
        && let Ok(target) = tokio::fs::canonicalize(&path).await
        && target != path
        && let Ok(target) = Location::from_native_path(&target)
    {
        online_only = provider.is_online_only(&target).await;
    }
    if online_only {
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
pub(in crate::media) async fn read_whole_file_within(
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
