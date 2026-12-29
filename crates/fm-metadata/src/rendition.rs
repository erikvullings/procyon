//! Full or screen-sized copies of pictures a web view cannot decode (task 0502): HEIC, AVIF,
//! TIFF, RAW and PSD as JPEG, PNG or WebP, turned upright and converted to sRGB.
//!
//! RAW and HEIF give the JPEG they carry (there is no demosaicing and no HEVC or AV1 decoder
//! here); hosts that have a system decoder for HEIF use that first and hand its output to
//! [`render_picture`].

use std::io::{self, BufReader, Cursor, Read, Seek};

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use tiff::decoder::{Decoder as TiffDecoder, DecodingResult};
use tiff::tags::Tag;

use crate::color::{cmyk_to_srgb, tiff_profile, to_srgb};
use crate::heif::{decode_heif_preview, is_supported_heif_extension};
use crate::psd::{decode_psd_rendition, is_supported_psd_extension};
use crate::raw_preview::{decode_raw_preview, is_supported_raw_preview_extension};
use crate::thumbnail::MAX_DECODED_BYTES;

/// Formats a rendition is made of (without the leading dot, lower case).
pub const RENDITION_EXTENSIONS: &[&str] = &[
    "heic", "heif", "hif", "avif", "tif", "tiff", "dng", "cr2", "cr3", "nef", "nrw", "arw", "sr2",
    "pef", "orf", "raf", "psd", "psb",
];

/// Longest edge and most pixels of a rendition; a larger picture is scaled down to fit.
pub const MAX_RENDITION_EDGE: u32 = 16_384;
const MAX_RENDITION_PIXELS: u64 = 100_000_000;
/// Largest encoded result.
const MAX_RENDITION_BYTES: usize = 128 * 1024 * 1024;
const JPEG_QUALITY: u8 = 90;

/// Whether [`render_rendition`] reads files with `extension`.
#[must_use]
pub fn is_rendition_extension(extension: &str) -> bool {
    RENDITION_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
}

/// Whether `extension` is better drawn by the operating system, which has the HEVC and AV1
/// decoders missing here.
#[must_use]
pub fn is_platform_rendition_extension(extension: &str) -> bool {
    is_supported_heif_extension(extension)
}

/// How a rendition is encoded. A transparent picture asked for as JPEG is written as PNG, which
/// keeps the transparency; WebP is lossless.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenditionFormat {
    /// JPEG.
    Jpeg,
    /// PNG.
    Png,
    /// Lossless WebP.
    Webp,
}

impl RenditionFormat {
    /// The query-parameter and cache-key name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RenditionFormat::Jpeg => "jpeg",
            RenditionFormat::Png => "png",
            RenditionFormat::Webp => "webp",
        }
    }

    /// Parses [`Self::as_str`].
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        [Self::Jpeg, Self::Png, Self::Webp]
            .into_iter()
            .find(|format| format.as_str() == value)
    }
}

/// Why there is no rendition.
#[derive(Debug, thiserror::Error)]
pub enum RenditionError {
    /// Not a picture this can read, or one too large or damaged to decode.
    #[error("unrecognized or unsupported picture")]
    Unsupported,
    /// The result could not be encoded.
    #[error("failed to encode the rendition: {0}")]
    Encode(image::ImageError),
}

/// The longest edge a `width` x `height` picture is delivered at, when it has to shrink.
fn fitting_edge(width: u32, height: u32, max_edge: Option<u32>) -> Option<u32> {
    let longest = width.max(height);
    let mut edge = max_edge.map_or(MAX_RENDITION_EDGE, |edge| edge.clamp(1, MAX_RENDITION_EDGE));
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_RENDITION_PIXELS {
        let scale = (MAX_RENDITION_PIXELS as f64 / pixels as f64).sqrt();
        edge = edge.min(((f64::from(longest) * scale) as u32).max(1));
    }
    (longest > edge).then_some(edge)
}

fn fit(image: DynamicImage, max_edge: Option<u32>) -> DynamicImage {
    match fitting_edge(image.width(), image.height(), max_edge) {
        Some(edge) => image.thumbnail(edge, edge),
        None => image,
    }
}

fn encode(image: &DynamicImage, format: RenditionFormat) -> Result<Vec<u8>, RenditionError> {
    let transparent =
        image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel.0[3] < u8::MAX);
    let mut out = Vec::new();
    let cursor = Cursor::new(&mut out);
    match format {
        RenditionFormat::Jpeg if !transparent => {
            let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(cursor, JPEG_QUALITY);
            image.to_rgb8().write_with_encoder(encoder)
        }
        RenditionFormat::Webp => {
            let mut cursor = cursor;
            image.write_to(&mut cursor, ImageFormat::WebP)
        }
        _ => {
            let mut cursor = cursor;
            image.write_to(&mut cursor, ImageFormat::Png)
        }
    }
    .map_err(RenditionError::Encode)?;
    if out.len() > MAX_RENDITION_BYTES {
        return Err(RenditionError::Unsupported);
    }
    Ok(out)
}

/// A picture decoded by the `image` crate: scaled, converted to sRGB, then turned upright.
fn raster<R: Read + Seek>(mut reader: R, max_edge: Option<u32>) -> Option<DynamicImage> {
    // Read before decoding: `image` does not report the profile of a TIFF.
    let tiff_icc = tiff_profile(&mut reader);
    let mut reader = ImageReader::new(BufReader::new(reader))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        return None;
    }
    let orientation = decoder.orientation().ok()?;
    let icc = tiff_icc.or_else(|| decoder.icc_profile().ok().flatten());
    let image = DynamicImage::from_decoder(decoder).ok()?;
    let mut image = to_srgb(fit(image, max_edge), icc.as_deref());
    image.apply_orientation(orientation);
    Some(image)
}

/// A CMYK TIFF, whose inks have to meet their profile before they become colours (`image` mixes
/// them first and the profile no longer applies). `None` for any other TIFF.
fn cmyk_tiff<R: Read + Seek>(
    reader: &mut R,
    max_edge: Option<u32>,
) -> Option<Result<DynamicImage, RenditionError>> {
    let mut limits = tiff::decoder::Limits::default();
    let most = usize::try_from(MAX_DECODED_BYTES).unwrap_or(usize::MAX);
    limits.decoding_buffer_size = most;
    limits.intermediate_buffer_size = most;
    let mut decoder = TiffDecoder::new(BufReader::new(reader))
        .ok()?
        .with_limits(limits);
    if !matches!(decoder.colortype().ok()?, tiff::ColorType::CMYK(8 | 16)) {
        return None;
    }
    let mut decode = move || -> Option<DynamicImage> {
        let (width, height) = decoder.dimensions().ok()?;
        if u64::from(width) * u64::from(height) * 8 > MAX_DECODED_BYTES {
            return None;
        }
        let icc = decoder.get_tag_u8_vec(Tag::IccProfile).ok();
        let orientation = decoder
            .get_tag_unsigned::<u16>(Tag::Orientation)
            .ok()
            .and_then(|value| u8::try_from(value).ok())
            .and_then(Orientation::from_exif)
            .unwrap_or(Orientation::NoTransforms);
        let inks = match decoder.read_image().ok()? {
            DecodingResult::U8(samples) => samples,
            DecodingResult::U16(samples) => {
                samples.iter().map(|sample| (sample >> 8) as u8).collect()
            }
            _ => return None,
        };
        // A planar file yields one plane only, which does not fill the picture.
        let inks = RgbaImage::from_raw(width, height, inks)?;
        let inks = fit(DynamicImage::ImageRgba8(inks), max_edge).into_rgba8();
        let mut image = DynamicImage::ImageRgb8(cmyk_to_srgb(&inks, icc.as_deref()));
        image.apply_orientation(orientation);
        Some(image)
    };
    Some(decode().ok_or(RenditionError::Unsupported))
}

/// The rendition of the `extension` file behind `reader`, at most `max_edge` long, or in full
/// size.
pub fn render_rendition<R: Read + Seek>(
    mut reader: R,
    extension: &str,
    max_edge: Option<u32>,
    format: RenditionFormat,
) -> Result<Vec<u8>, RenditionError> {
    let extension = extension.to_ascii_lowercase();
    let unsupported = |_| RenditionError::Unsupported;
    let image = if matches!(extension.as_str(), "tif" | "tiff") {
        match cmyk_tiff(&mut reader, max_edge) {
            Some(image) => image?,
            None => {
                reader
                    .seek(io::SeekFrom::Start(0))
                    .map_err(|_| RenditionError::Unsupported)?;
                raster(reader, max_edge).ok_or(RenditionError::Unsupported)?
            }
        }
    } else if is_supported_psd_extension(&extension) {
        // Rows are sampled down to about twice the wanted size while reading.
        let image = decode_psd_rendition(reader, max_edge).map_err(unsupported)?;
        fit(image, max_edge)
    } else if is_supported_raw_preview_extension(&extension) {
        let (image, icc) = decode_raw_preview(reader, max_edge).map_err(unsupported)?;
        to_srgb(fit(image, max_edge), icc.as_deref())
    } else if is_supported_heif_extension(&extension) {
        let (image, icc) =
            decode_heif_preview(reader, max_edge.unwrap_or(u32::MAX), true).map_err(unsupported)?;
        to_srgb(fit(image, max_edge), icc.as_deref())
    } else {
        return Err(RenditionError::Unsupported);
    };
    encode(&image, format)
}

/// The rendition of a picture another decoder already drew (encoded as PNG, JPEG, ...).
pub fn render_picture(
    bytes: &[u8],
    max_edge: Option<u32>,
    format: RenditionFormat,
) -> Result<Vec<u8>, RenditionError> {
    let image = raster(Cursor::new(bytes), max_edge).ok_or(RenditionError::Unsupported)?;
    encode(&image, format)
}

/// A 16-bit RGB TIFF of one colour (200, 100, 50 in 8 bits), for tests here and in other crates.
#[doc(hidden)]
#[must_use]
pub fn tiff_16_bit_for_tests(width: u32, height: u32) -> Vec<u8> {
    let samples = [0xC800_u16, 0x6400, 0x3200].repeat(width as usize * height as usize);
    let mut bytes = Vec::new();
    let written = tiff::encoder::TiffEncoder::new(Cursor::new(&mut bytes)).and_then(|mut tiff| {
        tiff.write_image::<tiff::encoder::colortype::RGB16>(width, height, &samples)
    });
    assert!(written.is_ok(), "a fixture");
    bytes
}

/// A CMYK TIFF of cyan ink with an EXIF `orientation`, for tests here and in other crates.
#[doc(hidden)]
#[must_use]
pub fn cmyk_tiff_for_tests(width: u32, height: u32, orientation: u16) -> Vec<u8> {
    let inks = [255_u8, 0, 0, 0].repeat(width as usize * height as usize);
    let mut bytes = Vec::new();
    let written = tiff::encoder::TiffEncoder::new(Cursor::new(&mut bytes)).and_then(|mut tiff| {
        let mut image = tiff.new_image::<tiff::encoder::colortype::CMYK8>(width, height)?;
        image.encoder().write_tag(Tag::Orientation, orientation)?;
        image.write_data(&inks)
    });
    assert!(written.is_ok(), "a fixture");
    bytes
}

#[cfg(test)]
mod tests;
