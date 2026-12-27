//! Thumbnails that read only the parts of a file they need (task 0500): the preview in a JPEG's
//! EXIF block, the `moov` box and one keyframe of a video, the objects leading to a PDF's first
//! image, the preview inside a TIFF, RAW or HEIF photo, the composite of a PSD.

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;

use fm_archive::{RangeReadStats, RangeReader};
use fm_domain::{EntryId, Location};
use fm_metadata::{
    EMBEDDED_PREVIEW_PREFIX_BYTES, GeneratedThumbnail, PartialPdfError, ThumbnailSize,
    generate_heif_thumbnail, generate_pdf_thumbnail_from, generate_psd_thumbnail,
    generate_raw_thumbnail, generate_video_thumbnail_from, is_supported_heif_extension,
    is_supported_pdf_extension, is_supported_psd_extension, is_supported_raw_preview_extension,
    is_supported_video_extension, thumbnail_from_embedded_preview,
};
use fm_vfs::{EntryRef, ProviderRegistry};
use tokio::io::AsyncReadExt;
use tokio::sync::OwnedSemaphorePermit;
use tokio_util::sync::CancellationToken;

use super::thumbnails::is_platform_only_extension;

/// Most bytes one thumbnail may fetch through ranges before it is given up.
const MAX_RANGED_BYTES: u64 = 64 * 1024 * 1024;

/// What a partial read came to.
pub(super) enum Partial {
    /// A thumbnail, from part of the file.
    Made(GeneratedThumbnail),
    /// There is none to be had; reading the whole file would not change that.
    Nothing,
    /// This needs the whole file (another format, no random access, a damaged structure).
    FullRead,
}

enum Format {
    Video,
    Raw,
    Pdf,
    Heif,
    Psd,
}

/// A [`RangeReader`] that stops once it has fetched `budget` bytes.
pub(super) struct Budgeted {
    reader: RangeReader,
    stats: Arc<RangeReadStats>,
    budget: u64,
}

impl Budgeted {
    pub(super) fn new(reader: RangeReader, budget: u64) -> Self {
        Self {
            stats: reader.stats(),
            reader,
            budget,
        }
    }
}

impl Read for Budgeted {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.stats.bytes() > self.budget {
            return Err(io::Error::other("read budget exceeded"));
        }
        self.reader.read(buffer)
    }
}

impl Seek for Budgeted {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.reader.seek(target)
    }
}

/// Makes the thumbnail of the `length`-byte file at `location` from parts of it, holding
/// `permit` for as long as work runs. Dropping the future stops the reads.
pub(super) async fn partial_thumbnail(
    providers: &ProviderRegistry,
    location: &Location,
    extension: &str,
    length: u64,
    size: ThumbnailSize,
    permit: Arc<OwnedSemaphorePermit>,
) -> Partial {
    if matches!(extension, "jpg" | "jpeg") {
        return match embedded_preview(providers, location, size).await {
            Some(generated) => Partial::Made(generated),
            None => Partial::FullRead,
        };
    }
    let format = if is_supported_video_extension(extension) {
        Format::Video
    } else if is_supported_raw_preview_extension(extension) {
        Format::Raw
    } else if is_supported_pdf_extension(extension) {
        Format::Pdf
    } else if is_supported_heif_extension(extension) {
        Format::Heif
    } else if is_supported_psd_extension(extension) {
        Format::Psd
    } else if is_platform_only_extension(extension) {
        // The platform was already asked; there is no point in reading the file.
        return Partial::Nothing;
    } else {
        return Partial::FullRead;
    };
    let Ok(provider) = providers.resolve(location) else {
        return Partial::FullRead;
    };
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    // Cancelled when this future is dropped (the request went away), which stops the reader.
    let cancellation = CancellationToken::new();
    let _stop_on_drop = cancellation.clone().drop_guard();
    let Ok(reader) = RangeReader::new(provider, entry, length, cancellation) else {
        return Partial::FullRead;
    };
    let reader = Budgeted::new(reader, MAX_RANGED_BYTES);
    // A plain TIFF carries no preview, but is an image we can decode.
    let plain_image = matches!(extension, "tif" | "tiff");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        match format {
            Format::Video => generate_video_thumbnail_from(reader, length, size)
                .map_or(Partial::Nothing, Partial::Made),
            Format::Raw => match generate_raw_thumbnail(reader, size) {
                Ok(generated) => Partial::Made(generated),
                Err(_) if plain_image => Partial::FullRead,
                Err(_) => Partial::Nothing,
            },
            Format::Heif => {
                generate_heif_thumbnail(reader, size).map_or(Partial::Nothing, Partial::Made)
            }
            Format::Psd => {
                generate_psd_thumbnail(reader, size).map_or(Partial::Nothing, Partial::Made)
            }
            Format::Pdf => match generate_pdf_thumbnail_from(reader, size) {
                Ok(generated) => Partial::Made(generated),
                Err(PartialPdfError::NoImage) => Partial::Nothing,
                Err(PartialPdfError::Unreadable) => Partial::FullRead,
            },
        }
    })
    .await
    // A parser that panicked on a hostile file has nothing to offer.
    .unwrap_or(Partial::Nothing)
}

/// [`generate_raw_thumbnail`] over a file that had to be read whole.
pub(super) fn raw_thumbnail_of(
    bytes: &[u8],
    size: ThumbnailSize,
) -> Result<GeneratedThumbnail, fm_metadata::ThumbnailError> {
    generate_raw_thumbnail(Cursor::new(bytes), size)
}

/// The tile of a JPEG made from the preview in its EXIF block, from a range read of its first
/// bytes; `None` for a file without a big enough preview, or a failed read.
async fn embedded_preview(
    providers: &ProviderRegistry,
    location: &Location,
    size: ThumbnailSize,
) -> Option<GeneratedThumbnail> {
    let prefix = read_range_prefix(providers, location, EMBEDDED_PREVIEW_PREFIX_BYTES).await?;
    let max_edge = size.max_dimension();
    tokio::task::spawn_blocking(move || thumbnail_from_embedded_preview(&prefix, max_edge))
        .await
        .ok()?
}

/// The first `limit` bytes of a file by a range read, or by reading from the start when the
/// provider has no random access.
async fn read_range_prefix(
    providers: &ProviderRegistry,
    location: &Location,
    limit: usize,
) -> Option<Vec<u8>> {
    let provider = providers.resolve(location).ok()?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    if let Ok(reader) = provider
        .read_range(&entry, 0, Some(limit as u64), CancellationToken::new())
        .await
    {
        let mut bytes = Vec::new();
        reader
            .take(limit as u64)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        return Some(bytes);
    }
    super::thumbnails::read_file_prefix(providers, location, limit)
        .await
        .ok()
}
