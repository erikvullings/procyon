//! Reduced images for the annotation job without a fixed size cap (task 0425).
//!
//! [`fm_vfs::FileSystemProvider::read_preview`] stays the first choice (OneDrive serves a
//! thumbnail and the original is never read). For every other source this reads the file without
//! holding it in memory, whatever its size:
//!
//! * local files are read **in place**;
//! * remote files are streamed to a temporary file in the job's own temp directory, which is
//!   always deleted afterwards (also on error and cancellation), and leftovers of a crash are
//!   removed by [`clean_stale_temp_files`] when a job starts;
//! * decoding is bounded by [`ReducedImageLimits`] (pixels and allocation), never by file size;
//! * RAW and HEIC files are not decoded at all: their largest embedded JPEG preview is cut out of
//!   the file and decoded instead, and a file without one is an error.
//!
//! The grid thumbnail path keeps its own 25 MB cap (`read_reduced_image`); this is a separate,
//! job-facing variant.

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use fm_domain::{EntryId, Location};
use fm_vfs::{EntryRef, PreviewRequest, ProviderRegistry};
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use thiserror::Error;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::preview::{ReducedImage, ReducedImageSource, provider_preview};

/// Prefix of the temporary files of streamed remote photos.
const TEMP_PREFIX: &str = "photo-";
/// Extension of the temporary files of streamed remote photos.
const TEMP_EXTENSION: &str = "part";

/// Bounds on decoding one image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReducedImageLimits {
    /// Most pixels (width times height) an image may have.
    pub max_pixels: u64,
    /// Most bytes the decoder may allocate.
    pub max_alloc: u64,
    /// Largest embedded JPEG preview cut out of a RAW or HEIC file.
    pub max_embedded_preview_bytes: u64,
}

impl Default for ReducedImageLimits {
    fn default() -> Self {
        Self {
            // 200 MP: bigger than any camera sensor in common use, small enough that a crafted
            // header cannot ask for gigabytes.
            max_pixels: 200_000_000,
            max_alloc: 1024 * 1024 * 1024,
            max_embedded_preview_bytes: 64 * 1024 * 1024,
        }
    }
}

/// Why a reduced image could not be produced.
#[derive(Debug, Error)]
pub enum ReducedImageError {
    /// The job was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// The provider or the location failed.
    #[error("{0}")]
    Application(#[from] ApplicationError),
    /// Reading or writing a file failed.
    #[error("image I/O failed: {0}")]
    Io(#[from] std::io::Error),
    /// The image has more pixels than [`ReducedImageLimits::max_pixels`].
    #[error("image has {pixels} pixels, more than the limit of {limit}")]
    TooManyPixels {
        /// Pixels the header declares.
        pixels: u64,
        /// The limit.
        limit: u64,
    },
    /// A RAW or HEIC file without an embedded JPEG preview.
    #[error("the file has no embedded JPEG preview")]
    NoEmbeddedPreview,
    /// The bytes did not decode, or exceeded the decoder's allocation limit.
    #[error("image could not be decoded: {0}")]
    Decode(String),
}

/// Returns an image of at most `max_edge` pixels on its longest edge, from the provider when it
/// can serve one and from the file otherwise (see the module documentation).
///
/// # Errors
///
/// [`ReducedImageError`]; temporary files are removed on every path.
pub async fn read_reduced_image_bounded(
    providers: &ProviderRegistry,
    location: &Location,
    max_edge: u32,
    limits: ReducedImageLimits,
    temp_dir: &Path,
    cancellation: &CancellationToken,
) -> Result<ReducedImage, ReducedImageError> {
    let max_edge = PreviewRequest::new(max_edge).max_edge;
    if cancellation.is_cancelled() {
        return Err(ReducedImageError::Cancelled);
    }
    if let Some(preview) = provider_preview(providers, location, max_edge, cancellation).await? {
        return Ok(ReducedImage {
            bytes: preview.bytes,
            content_type: preview.content_type,
            width: preview.width,
            height: preview.height,
            source: ReducedImageSource::Provider,
        });
    }
    if let Ok(path) = location.to_native_path() {
        return reduce_file_blocking(path, max_edge, limits, cancellation, None).await;
    }
    let temp = TempFile::create(temp_dir)?;
    stream_to_file(providers, location, &temp, cancellation).await?;
    let path = temp.path().to_owned();
    // `temp` stays alive until the decode below finished, then drops and deletes the file.
    reduce_file_blocking(path, max_edge, limits, cancellation, Some(temp)).await
}

/// Removes temporary files an earlier, crashed job left behind. Returns how many were removed.
///
/// # Errors
///
/// A directory that exists but cannot be read.
pub fn clean_stale_temp_files(temp_dir: &Path) -> std::io::Result<usize> {
    let entries = match std::fs::read_dir(temp_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let is_ours = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(TEMP_PREFIX))
            && path
                .extension()
                .is_some_and(|extension| extension == TEMP_EXTENSION);
        if is_ours && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

/// A temporary file deleted when dropped.
struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn create(directory: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(directory)?;
        let path = directory.join(format!(
            "{TEMP_PREFIX}{}.{TEMP_EXTENSION}",
            uuid::Uuid::new_v4().simple()
        ));
        File::create(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

async fn stream_to_file(
    providers: &ProviderRegistry,
    location: &Location,
    temp: &TempFile,
    cancellation: &CancellationToken,
) -> Result<(), ReducedImageError> {
    let provider = providers
        .resolve(location)
        .map_err(ApplicationError::from)?;
    provider
        .capabilities_for(location)
        .map_err(ApplicationError::from)?
        .require(fm_vfs::ProviderCapabilities::READ)
        .map_err(ApplicationError::from)?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    let mut reader = provider
        .open_read(&entry, cancellation.clone())
        .await
        .map_err(ApplicationError::from)?;
    let mut file = tokio::fs::File::create(temp.path()).await?;
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = tokio::select! {
            () = cancellation.cancelled() => return Err(ReducedImageError::Cancelled),
            read = reader.read(&mut buffer) => read?,
        };
        if read == 0 {
            break;
        }
        tokio::io::AsyncWriteExt::write_all(&mut file, &buffer[..read]).await?;
    }
    tokio::io::AsyncWriteExt::flush(&mut file).await?;
    Ok(())
}

async fn reduce_file_blocking(
    path: PathBuf,
    max_edge: u32,
    limits: ReducedImageLimits,
    cancellation: &CancellationToken,
    keep_alive: Option<TempFile>,
) -> Result<ReducedImage, ReducedImageError> {
    let token = cancellation.clone();
    let work = tokio::task::spawn_blocking(move || {
        let result = reduce_file(&path, max_edge, limits, &token);
        drop(keep_alive);
        result
    });
    tokio::select! {
        () = cancellation.cancelled() => Err(ReducedImageError::Cancelled),
        joined = work => joined.map_err(|_| ReducedImageError::Application(ApplicationError::Internal))?,
    }
}

fn reduce_file(
    path: &Path,
    max_edge: u32,
    limits: ReducedImageLimits,
    cancellation: &CancellationToken,
) -> Result<ReducedImage, ReducedImageError> {
    let mut file = File::open(path)?;
    let mut header = [0_u8; 32];
    let header_len = file.read(&mut header)?;
    file.seek(SeekFrom::Start(0))?;
    let decodable = image::guess_format(&header[..header_len]).is_ok_and(|format| {
        matches!(
            format,
            ImageFormat::Jpeg
                | ImageFormat::Png
                | ImageFormat::Gif
                | ImageFormat::WebP
                | ImageFormat::Ico
        )
    });
    if decodable {
        return decode_reduced(BufReader::new(file), max_edge, limits);
    }
    // RAW (TIFF or Canon CR3), HEIC and the like: decode the embedded JPEG preview only.
    let mut candidates =
        embedded_jpegs(&mut file, limits.max_embedded_preview_bytes, cancellation)?;
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.length));
    let mut last_error = ReducedImageError::NoEmbeddedPreview;
    for candidate in candidates.into_iter().take(4) {
        if cancellation.is_cancelled() {
            return Err(ReducedImageError::Cancelled);
        }
        let capacity = usize::try_from(candidate.length).unwrap_or(0);
        let mut bytes = Vec::with_capacity(capacity);
        file.seek(SeekFrom::Start(candidate.offset))?;
        (&mut file).take(candidate.length).read_to_end(&mut bytes)?;
        match decode_reduced(Cursor::new(bytes), max_edge, limits) {
            Ok(image) => return Ok(image),
            Err(error @ ReducedImageError::TooManyPixels { .. }) => return Err(error),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

fn decode_reduced<R: std::io::BufRead + Seek>(
    mut source: R,
    max_edge: u32,
    limits: ReducedImageLimits,
) -> Result<ReducedImage, ReducedImageError> {
    let decode_error = |error: image::ImageError| ReducedImageError::Decode(error.to_string());
    // The header gives the size without decoding: refuse a huge image before allocating for it.
    let (width, height) = ImageReader::new(&mut source)
        .with_guessed_format()?
        .into_dimensions()
        .map_err(decode_error)?;
    let pixels = u64::from(width) * u64::from(height);
    if pixels > limits.max_pixels {
        return Err(ReducedImageError::TooManyPixels {
            pixels,
            limit: limits.max_pixels,
        });
    }
    source.rewind()?;
    let mut reader = ImageReader::new(&mut source).with_guessed_format()?;
    let mut decode_limits = Limits::default();
    decode_limits.max_alloc = Some(limits.max_alloc);
    reader.limits(decode_limits);
    // Reduced images are upright: later stages (embeddings, captions, faces) never see a
    // sideways or upside-down photo. A decoder without orientation data leaves it as stored.
    let mut decoder = reader.into_decoder().map_err(decode_error)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut decoded = DynamicImage::from_decoder(decoder).map_err(decode_error)?;
    decoded.apply_orientation(orientation);
    let reduced = decoded.thumbnail(max_edge, max_edge);
    let (format, content_type) = if reduced.color().has_alpha()
        && reduced
            .to_rgba8()
            .pixels()
            .any(|pixel| pixel.0[3] < u8::MAX)
    {
        (ImageFormat::Png, "image/png")
    } else {
        (ImageFormat::Jpeg, "image/jpeg")
    };
    let mut bytes = Vec::new();
    // JPEG has no alpha: flatten an opaque-with-alpha-channel image first.
    let to_encode = if format == ImageFormat::Jpeg {
        DynamicImage::ImageRgb8(reduced.to_rgb8())
    } else {
        reduced
    };
    to_encode
        .write_to(&mut Cursor::new(&mut bytes), format)
        .map_err(decode_error)?;
    Ok(ReducedImage {
        bytes,
        content_type: content_type.to_owned(),
        width: Some(to_encode.width()),
        height: Some(to_encode.height()),
        source: ReducedImageSource::FullFileFallback,
    })
}

/// Where an embedded JPEG sits in a container file.
struct EmbeddedJpeg {
    offset: u64,
    length: u64,
}

/// Smallest embedded JPEG worth decoding; anything shorter is a tag, not a picture.
const MIN_EMBEDDED_JPEG_BYTES: u64 = 2048;
/// Most `FF D8 FF` signatures followed up in one file.
const MAX_JPEG_CANDIDATES: usize = 256;

/// Finds every well-formed JPEG stream embedded in `file`, reading it in chunks: the file is
/// never held in memory, so its size does not matter.
fn embedded_jpegs(
    file: &mut File,
    max_bytes: u64,
    cancellation: &CancellationToken,
) -> Result<Vec<EmbeddedJpeg>, ReducedImageError> {
    file.seek(SeekFrom::Start(0))?;
    let mut offsets = Vec::new();
    let mut chunk = vec![0_u8; 1024 * 1024];
    let mut position = 0_u64;
    let mut carry: Vec<u8> = Vec::new();
    loop {
        if cancellation.is_cancelled() {
            return Err(ReducedImageError::Cancelled);
        }
        let read = file.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        let mut window = std::mem::take(&mut carry);
        let window_start = position - window.len() as u64;
        window.extend_from_slice(&chunk[..read]);
        for (index, triple) in window.windows(3).enumerate() {
            if triple == [0xFF, 0xD8, 0xFF] && offsets.len() < MAX_JPEG_CANDIDATES {
                offsets.push(window_start + index as u64);
            }
        }
        carry = window[window.len().saturating_sub(2)..].to_vec();
        position += read as u64;
    }
    let mut found = Vec::new();
    for offset in offsets {
        if cancellation.is_cancelled() {
            return Err(ReducedImageError::Cancelled);
        }
        if let Some(length) = jpeg_length(file, offset, max_bytes)?
            && length >= MIN_EMBEDDED_JPEG_BYTES
        {
            found.push(EmbeddedJpeg { offset, length });
        }
    }
    Ok(found)
}

/// Walks the marker segments of the JPEG starting at `offset` and returns its length up to and
/// including the end-of-image marker, or `None` when the stream is cut short or malformed.
fn jpeg_length(
    file: &mut File,
    offset: u64,
    max_bytes: u64,
) -> Result<Option<u64>, ReducedImageError> {
    file.seek(SeekFrom::Start(offset + 2))?;
    let mut reader = BufReader::new(&mut *file);
    let mut consumed = 2_u64;
    let mut byte = [0_u8; 1];
    loop {
        if consumed > max_bytes {
            return Ok(None);
        }
        // Find the next marker: 0xFF, then any number of fill 0xFF, then the marker code.
        if reader.read(&mut byte)? == 0 {
            return Ok(None);
        }
        consumed += 1;
        if byte[0] != 0xFF {
            return Ok(None);
        }
        let marker = loop {
            if reader.read(&mut byte)? == 0 {
                return Ok(None);
            }
            consumed += 1;
            if byte[0] != 0xFF {
                break byte[0];
            }
        };
        match marker {
            0xD9 => return Ok(Some(consumed)),
            0x00 | 0x01 | 0xD0..=0xD8 => {}
            _ => {
                let mut length = [0_u8; 2];
                if reader.read_exact(&mut length).is_err() {
                    return Ok(None);
                }
                let length = u64::from(u16::from_be_bytes(length));
                if length < 2 {
                    return Ok(None);
                }
                let mut skip = vec![0_u8; usize::try_from(length - 2).unwrap_or(0)];
                if reader.read_exact(&mut skip).is_err() {
                    return Ok(None);
                }
                consumed += length;
                if marker == 0xDA {
                    // Entropy-coded data: runs to the next marker that is not a stuffed 0xFF00
                    // or a restart marker.
                    loop {
                        if consumed > max_bytes || reader.read(&mut byte)? == 0 {
                            return Ok(None);
                        }
                        consumed += 1;
                        if byte[0] != 0xFF {
                            continue;
                        }
                        let mut next = [0_u8; 1];
                        if reader.read(&mut next)? == 0 {
                            return Ok(None);
                        }
                        consumed += 1;
                        if next[0] == 0x00 || (0xD0..=0xD7).contains(&next[0]) {
                            continue;
                        }
                        if next[0] == 0xD9 {
                            return Ok(Some(consumed));
                        }
                        // Another segment (a progressive JPEG's next table or scan): handle the
                        // marker in the outer loop by pretending it was just read.
                        let mut length = [0_u8; 2];
                        if reader.read_exact(&mut length).is_err() {
                            return Ok(None);
                        }
                        let segment = u64::from(u16::from_be_bytes(length));
                        if segment < 2 {
                            return Ok(None);
                        }
                        let mut skip = vec![0_u8; usize::try_from(segment - 2).unwrap_or(0)];
                        if reader.read_exact(&mut skip).is_err() {
                            return Ok(None);
                        }
                        consumed += segment;
                        if next[0] == 0xDA {
                            continue;
                        }
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::time::Duration;

    use fm_vfs_onedrive::fixture::GraphFixture;

    use super::*;
    use crate::photos::test_support::{
        SlowProvider, jpeg_bytes, local, onedrive, png_bytes, registry,
    };

    fn limits() -> ReducedImageLimits {
        ReducedImageLimits::default()
    }

    fn temp_leftovers(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn reduce(
        providers: &ProviderRegistry,
        location: &Location,
        temp: &Path,
    ) -> Result<ReducedImage, ReducedImageError> {
        read_reduced_image_bounded(
            providers,
            location,
            400,
            limits(),
            temp,
            &CancellationToken::new(),
        )
        .await
    }

    #[tokio::test]
    async fn a_local_file_over_the_grid_cap_is_read_in_place_and_downscaled() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("big.png");
        let mut bytes = png_bytes(1600, 800);
        // Trailing bytes after the image make the file larger than the grid thumbnail's cap.
        bytes.extend(std::iter::repeat_n(0_u8, 26 * 1024 * 1024));
        std::fs::write(&path, &bytes).expect("write");
        let providers = registry(None);
        let photo = local(&path);

        let image = reduce(&providers, &photo, &dir.path().join("tmp"))
            .await
            .expect("reduced");

        let decoded = image::load_from_memory(&image.bytes).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), (400, 200));
        assert_eq!(image.source, ReducedImageSource::FullFileFallback);
        assert!(
            !dir.path().join("tmp").exists(),
            "a local file is read in place: no temp file, not even the directory"
        );
        // The grid path keeps its cap.
        assert!(
            crate::media::preview::read_reduced_image(
                &providers,
                &photo,
                400,
                &CancellationToken::new()
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn decoding_is_bounded_by_pixels_not_by_file_size() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("wide.png");
        std::fs::write(&path, png_bytes(1000, 1000)).expect("write");
        let providers = registry(None);

        let result = read_reduced_image_bounded(
            &providers,
            &local(&path),
            400,
            ReducedImageLimits {
                max_pixels: 500_000,
                ..limits()
            },
            dir.path(),
            &CancellationToken::new(),
        )
        .await;

        assert!(matches!(
            result,
            Err(ReducedImageError::TooManyPixels {
                pixels: 1_000_000,
                limit: 500_000
            })
        ));
    }

    #[tokio::test]
    async fn the_allocation_limit_stops_a_decode_that_would_need_too_much_memory() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("a.png");
        std::fs::write(&path, png_bytes(1000, 1000)).expect("write");

        let result = read_reduced_image_bounded(
            &registry(None),
            &local(&path),
            400,
            ReducedImageLimits {
                max_alloc: 1024,
                ..limits()
            },
            dir.path(),
            &CancellationToken::new(),
        )
        .await;

        assert!(
            matches!(result, Err(ReducedImageError::Decode(_))),
            "{result:?}"
        );
    }

    fn fake_raw(with_preview: bool) -> Vec<u8> {
        let mut file = b"II*\0\x08\0\0\0".to_vec();
        file.extend(std::iter::repeat_n(0x11_u8, 5000));
        if with_preview {
            // A tiny thumbnail first, then the full-size preview: the larger one must win.
            file.extend(jpeg_bytes(160, 120));
            file.extend(std::iter::repeat_n(0x22_u8, 3000));
            file.extend(jpeg_bytes(1200, 800));
        }
        file.extend(std::iter::repeat_n(0x33_u8, 4000));
        file
    }

    #[tokio::test]
    async fn a_raw_file_is_reduced_from_its_largest_embedded_jpeg_without_decoding_the_raw() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("shot.nef");
        std::fs::write(&path, fake_raw(true)).expect("write");

        let image = reduce(&registry(None), &local(&path), dir.path())
            .await
            .expect("reduced");

        let decoded = image::load_from_memory(&image.bytes).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), (400, 267));
    }

    #[tokio::test]
    async fn a_raw_file_without_an_embedded_preview_is_a_typed_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("shot.nef");
        std::fs::write(&path, fake_raw(false)).expect("write");

        let result = reduce(&registry(None), &local(&path), dir.path()).await;

        assert!(
            matches!(result, Err(ReducedImageError::NoEmbeddedPreview)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn a_remote_file_is_streamed_to_a_temp_file_that_is_deleted_afterwards() {
        let fixture = GraphFixture::start().await;
        fixture
            .create_file("", "photo.png", &png_bytes(1600, 800))
            .await;
        let providers = registry(Some(&fixture));
        let temp = tempfile::tempdir().expect("temp dir");

        let image = reduce(&providers, &onedrive("photo.png"), temp.path())
            .await
            .expect("reduced");

        let decoded = image::load_from_memory(&image.bytes).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), (400, 200));
        assert!(temp_leftovers(temp.path()).is_empty());
    }

    #[tokio::test]
    async fn a_remote_raw_file_is_reduced_from_its_embedded_preview_through_the_temp_file() {
        let fixture = GraphFixture::start().await;
        fixture.create_file("", "shot.nef", &fake_raw(true)).await;
        let temp = tempfile::tempdir().expect("temp dir");

        let image = reduce(
            &registry(Some(&fixture)),
            &onedrive("shot.nef"),
            temp.path(),
        )
        .await
        .expect("reduced");

        assert_eq!(
            image::load_from_memory(&image.bytes)
                .expect("decode")
                .width(),
            400
        );
        assert!(temp_leftovers(temp.path()).is_empty());
    }

    #[tokio::test]
    async fn the_temp_file_is_deleted_when_the_image_does_not_decode() {
        let fixture = GraphFixture::start().await;
        fixture
            .create_file("", "broken.jpg", b"this is not an image at all")
            .await;
        let temp = tempfile::tempdir().expect("temp dir");

        let result = reduce(
            &registry(Some(&fixture)),
            &onedrive("broken.jpg"),
            temp.path(),
        )
        .await;

        assert!(result.is_err());
        assert!(temp_leftovers(temp.path()).is_empty());
    }

    #[tokio::test]
    async fn cancelling_mid_stream_stops_the_read_and_deletes_the_temp_file() {
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(SlowProvider));
        let temp = tempfile::tempdir().expect("temp dir");
        let photo = Location::parse("slow://host/forever.jpg").expect("location");
        let cancellation = CancellationToken::new();
        let trigger = cancellation.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            trigger.cancel();
        });

        let result = read_reduced_image_bounded(
            &providers,
            &photo,
            400,
            limits(),
            temp.path(),
            &cancellation,
        )
        .await;

        assert!(matches!(result, Err(ReducedImageError::Cancelled)));
        assert!(temp_leftovers(temp.path()).is_empty());
    }

    /// A JPEG of `width` x `height` whose left half is red and right half blue, with an EXIF
    /// APP1 segment declaring `orientation` (1 to 8).
    fn jpeg_with_orientation(width: u32, height: u32, orientation: u16) -> Vec<u8> {
        let mut pixels = image::RgbImage::new(width, height);
        for (x, _, pixel) in pixels.enumerate_pixels_mut() {
            *pixel = if x < width / 2 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            };
        }
        let mut encoded = Vec::new();
        image::DynamicImage::ImageRgb8(pixels)
            .write_to(&mut Cursor::new(&mut encoded), ImageFormat::Jpeg)
            .expect("encode");
        // Big-endian TIFF header, one IFD entry: tag 0x0112 (orientation), SHORT, count 1.
        let mut exif = b"Exif\0\0MM\0\x2A\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
        exif.extend_from_slice(&orientation.to_be_bytes());
        exif.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut segment = vec![0xFF, 0xE1];
        segment.extend_from_slice(&u16::try_from(exif.len() + 2).expect("small").to_be_bytes());
        segment.extend_from_slice(&exif);
        let mut with_exif = encoded[..2].to_vec();
        with_exif.extend_from_slice(&segment);
        with_exif.extend_from_slice(&encoded[2..]);
        with_exif
    }

    fn is_red(pixel: image::Rgb<u8>) -> bool {
        pixel.0[0] > 180 && pixel.0[2] < 90
    }

    fn is_blue(pixel: image::Rgb<u8>) -> bool {
        pixel.0[2] > 180 && pixel.0[0] < 90
    }

    #[tokio::test]
    async fn reduced_images_are_rotated_upright_per_exif_orientation() {
        // A landscape source of 600x400 (red left, blue right). Orientation 3 is upside down,
        // 6 and 8 need a quarter turn, so they come out portrait.
        let dir = tempfile::tempdir().expect("temp dir");
        let providers = registry(None);
        for (orientation, portrait) in [(1_u16, false), (3, false), (6, true), (8, true)] {
            let path = dir.path().join(format!("o{orientation}.jpg"));
            std::fs::write(&path, jpeg_with_orientation(600, 400, orientation)).expect("write");
            let image = reduce(&providers, &local(&path), &dir.path().join("tmp"))
                .await
                .expect("reduced");
            let decoded = image::load_from_memory(&image.bytes)
                .expect("decode")
                .to_rgb8();
            assert_eq!(
                decoded.height() > decoded.width(),
                portrait,
                "orientation {orientation}"
            );
            assert_eq!(image.width, Some(decoded.width()));
            let (w, h) = (decoded.width(), decoded.height());
            let (left, right, top, bottom) = (
                *decoded.get_pixel(w / 4, h / 2),
                *decoded.get_pixel(3 * w / 4, h / 2),
                *decoded.get_pixel(w / 2, h / 4),
                *decoded.get_pixel(w / 2, 3 * h / 4),
            );
            match orientation {
                // Upright as stored: red on the left.
                1 => assert!(is_red(left) && is_blue(right)),
                // Rotated by 180 degrees: red moves to the right.
                3 => assert!(is_blue(left) && is_red(right)),
                // 6: rotate 90 degrees clockwise: the left (red) half ends up on top.
                6 => assert!(is_red(top) && is_blue(bottom)),
                // 8: rotate 90 degrees counter-clockwise: the left (red) half ends up at the bottom.
                8 => assert!(is_blue(top) && is_red(bottom)),
                _ => unreachable!(),
            }
        }
    }

    #[tokio::test]
    async fn a_file_without_orientation_data_is_left_as_stored() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("plain.jpg");
        std::fs::write(&path, jpeg_bytes(600, 400)).expect("write");
        let image = reduce(&registry(None), &local(&path), &dir.path().join("tmp"))
            .await
            .expect("reduced");
        let decoded = image::load_from_memory(&image.bytes).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), (400, 267));
    }

    #[tokio::test]
    async fn a_provider_thumbnail_is_used_without_any_temp_file() {
        let fixture = GraphFixture::start().await;
        fixture
            .create_file("", "photo.png", &png_bytes(1600, 800))
            .await;
        fixture
            .set_thumbnail("photo.png", &png_bytes(512, 256), "image/png", 512, 256)
            .await;
        let temp = tempfile::tempdir().expect("temp dir");

        let image = reduce(
            &registry(Some(&fixture)),
            &onedrive("photo.png"),
            temp.path(),
        )
        .await
        .expect("reduced");

        assert_eq!(image.source, ReducedImageSource::Provider);
        assert!(temp_leftovers(temp.path()).is_empty());
    }

    #[test]
    fn jpeg_length_follows_stuffed_bytes_restart_markers_and_a_second_scan() {
        let stream: Vec<u8> = vec![
            0xFF, 0xD8, // SOI
            0xFF, 0xC4, 0x00, 0x04, 0x00, 0x00, // DHT
            0xFF, 0xDA, 0x00, 0x04, 0x00, 0x00, // SOS, first scan
            0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0,
            0x56, // data: stuffed 0xFF and a restart marker
            0xFF, 0xC4, 0x00, 0x04, 0x00, 0x00, // DHT between scans (progressive)
            0xFF, 0xDA, 0x00, 0x04, 0x00, 0x00, // SOS, second scan
            0x78, 0x9A, //
            0xFF, 0xD9, // EOI
        ];
        let mut file_bytes = vec![0xAA; 10];
        file_bytes.extend(&stream);
        file_bytes.extend([0xBB; 10]);
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("x.bin");
        std::fs::write(&path, &file_bytes).expect("write");
        let mut file = File::open(&path).expect("open");

        let length = jpeg_length(&mut file, 10, 1 << 20).expect("read");

        assert_eq!(length, Some(stream.len() as u64));
        // A stream cut off before its EOI has no length.
        std::fs::write(&path, &stream[..stream.len() - 2]).expect("write");
        let mut file = File::open(&path).expect("open");
        assert_eq!(jpeg_length(&mut file, 0, 1 << 20).expect("read"), None);
    }

    #[test]
    fn stale_temp_files_are_removed_and_other_files_are_left_alone() {
        let dir = tempfile::tempdir().expect("temp dir");
        for name in ["photo-aaa.part", "photo-bbb.part"] {
            std::fs::File::create(dir.path().join(name)).expect("create");
        }
        let mut keep = std::fs::File::create(dir.path().join("notes.txt")).expect("create");
        keep.write_all(b"keep").expect("write");

        assert_eq!(clean_stale_temp_files(dir.path()).expect("clean"), 2);

        assert_eq!(temp_leftovers(dir.path()), ["notes.txt"]);
        assert_eq!(
            clean_stale_temp_files(&dir.path().join("missing")).expect("missing dir"),
            0
        );
    }
}
