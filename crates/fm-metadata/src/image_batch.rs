//! Batch image transforms (task 0536): resize, convert, rotate and flip, and stripping metadata,
//! combined in one [`ImagePlan`] so a preset can do several at once.
//!
//! Pixels are only re-encoded when the plan needs it. Otherwise the metadata containers are
//! rewritten (task 0274) and the picture data stays byte for byte, rotation included, which is
//! then recorded in the EXIF orientation.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::tiff::TiffEncoder;
use image::codecs::webp::WebPEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
use thiserror::Error;

use crate::image_edit::{
    Change, EditableField, ImageEdit, apply_image_edit, copy_jpeg_text_metadata, editable_fields,
};

/// A quarter turn or mirroring of the picture as it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// 90 degrees clockwise.
    Clockwise,
    /// 180 degrees.
    Half,
    /// 90 degrees anticlockwise.
    Anticlockwise,
    /// Mirror left to right.
    FlipHorizontal,
    /// Mirror top to bottom.
    FlipVertical,
}

/// The size a resize aims for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeTo {
    /// The longer side in pixels.
    LongestSide(u32),
    /// The width in pixels.
    Width(u32),
    /// The height in pixels.
    Height(u32),
    /// A percentage of the current size.
    Percent(u32),
}

/// A resize that keeps the aspect ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resize {
    /// Target size.
    pub to: ResizeTo,
    /// Leave pictures that are already small enough alone.
    pub only_shrink: bool,
}

/// A format the build can encode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat {
    /// JPEG.
    Jpeg,
    /// PNG.
    Png,
    /// Lossless WebP.
    Webp,
    /// TIFF.
    Tiff,
}

impl OutputFormat {
    /// The usual file extension.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Tiff => "tif",
        }
    }

    fn of(format: ImageFormat) -> Option<Self> {
        match format {
            ImageFormat::Jpeg => Some(Self::Jpeg),
            ImageFormat::Png => Some(Self::Png),
            ImageFormat::WebP => Some(Self::Webp),
            ImageFormat::Tiff => Some(Self::Tiff),
            _ => None,
        }
    }
}

/// Metadata that survives stripping. The orientation always does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptField {
    /// Copyright notice.
    Copyright,
    /// Author or artist.
    Author,
    /// Capture time.
    DateTaken,
}

/// What happens to the metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MetadataPolicy {
    /// Keep it (thumbnails aside when the picture is re-encoded).
    #[default]
    Keep,
    /// Keep it but the GPS position.
    RemoveLocation,
    /// Remove everything but these fields.
    Strip(Vec<KeptField>),
}

/// What to do with each picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePlan {
    /// Rotate or mirror.
    pub turn: Option<Turn>,
    /// Re-encode a rotated picture instead of only recording its orientation.
    pub rotate_pixels: bool,
    /// Scale.
    pub resize: Option<Resize>,
    /// Convert to another format; `None` keeps the source's.
    pub format: Option<OutputFormat>,
    /// JPEG quality, 1 to 100.
    pub quality: u8,
    /// Metadata handling.
    pub metadata: MetadataPolicy,
}

impl Default for ImagePlan {
    fn default() -> Self {
        Self {
            turn: None,
            rotate_pixels: false,
            resize: None,
            format: None,
            quality: 85,
            metadata: MetadataPolicy::Keep,
        }
    }
}

/// Something the person should know about a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageNote {
    /// A lossy picture was decoded and encoded again.
    Reencoded,
    /// Only the first frame of an animation was kept.
    FirstFrameOnly,
    /// Some metadata could not be stored in the output format.
    MetadataNotCarried,
}

impl ImageNote {
    /// Stable identifier used on the wire.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Reencoded => "reencoded",
            Self::FirstFrameOnly => "firstFrameOnly",
            Self::MetadataNotCarried => "metadataNotCarried",
        }
    }
}

/// A transformed picture.
#[derive(Debug, Clone)]
pub struct TransformedImage {
    /// The new file's content.
    pub bytes: Vec<u8>,
    /// Extension matching `bytes`.
    pub extension: &'static str,
    /// Whether the pixels were encoded again.
    pub reencoded: bool,
    /// Caveats.
    pub notes: Vec<ImageNote>,
}

/// Why a picture was not transformed.
#[derive(Debug, Error)]
pub enum ImageBatchError {
    /// Not a format this build can read and write.
    #[error("this image format is not supported")]
    UnsupportedFormat,
    /// The plan asks for nothing that changes this picture.
    #[error("there is nothing to change")]
    NothingToDo,
    /// A size or quality outside its range.
    #[error("invalid size or quality")]
    InvalidValue,
    /// Damaged or oversized input.
    #[error("could not read the image: {0}")]
    Decode(String),
    /// The output could not be written.
    #[error("could not write the image: {0}")]
    Encode(String),
}

/// Largest side a resize may ask for.
const MAX_SIDE: u32 = 30_000;

/// Carries out `plan` on the bytes of one image.
///
/// # Errors
///
/// Fails without output for unsupported or damaged images and invalid values.
pub fn transform_image(
    bytes: &[u8],
    plan: &ImagePlan,
) -> Result<TransformedImage, ImageBatchError> {
    validate(plan)?;
    let source = image::guess_format(bytes).map_err(|_| ImageBatchError::UnsupportedFormat)?;
    let reader = ImageReader::with_format(Cursor::new(bytes), source);
    let mut decoder = reader
        .into_decoder()
        .map_err(|error| ImageBatchError::Decode(error.to_string()))?;
    let (width, height) = decoder.dimensions();
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let shown = if swaps_sides(orientation) {
        (height, width)
    } else {
        (width, height)
    };
    let turned = match plan.turn {
        Some(Turn::Clockwise | Turn::Anticlockwise) => (shown.1, shown.0),
        _ => shown,
    };
    let size = plan
        .resize
        .and_then(|resize| resized(turned, resize))
        .filter(|size| *size != turned);
    let same_format = OutputFormat::of(source);
    let target = plan.format.or(same_format);
    let converts = plan.format.is_some() && plan.format != same_format;

    if size.is_none() && !converts && !(plan.turn.is_some() && plan.rotate_pixels) {
        match rewrite_metadata(bytes, plan, orientation, same_format)? {
            Some(rewritten) => return Ok(rewritten),
            // Metadata that only re-encoding can remove or turn.
            None if plan.turn.is_some() || plan.metadata != MetadataPolicy::Keep => {}
            None => return Err(ImageBatchError::NothingToDo),
        }
    }

    let target = target.ok_or(ImageBatchError::UnsupportedFormat)?;
    let mut notes = Vec::new();
    if has_more_frames(bytes, source) {
        notes.push(ImageNote::FirstFrameOnly);
    }
    let profile = decoder.icc_profile().unwrap_or_default();
    let source_exif = match plan.metadata {
        MetadataPolicy::Strip(_) => None,
        _ => decoder.exif_metadata().unwrap_or_default(),
    };
    let mut picture = DynamicImage::from_decoder(decoder)
        .map_err(|error| ImageBatchError::Decode(error.to_string()))?;
    picture.apply_orientation(orientation);
    if let Some(turn) = plan.turn {
        picture.apply_orientation(turn_as_orientation(turn));
    }
    if let Some((width, height)) = size {
        picture = picture.resize_exact(width, height, FilterType::Lanczos3);
    }
    let had_exif = source_exif.is_some();
    let exif = source_exif
        .and_then(|exif| scrubbed_exif(exif, plan.metadata == MetadataPolicy::RemoveLocation));
    // TIFF has no separate EXIF block to hand over.
    let lost = had_exif && (exif.is_none() || target == OutputFormat::Tiff);
    let mut output = encode(&picture, target, plan.quality, profile, exif)?;
    if !carry_text_metadata(bytes, source, &mut output, target, &plan.metadata) || lost {
        notes.push(ImageNote::MetadataNotCarried);
    }
    if matches!(source, ImageFormat::Jpeg) {
        notes.push(ImageNote::Reencoded);
    }
    Ok(TransformedImage {
        bytes: output,
        extension: target.extension(),
        reencoded: true,
        notes,
    })
}

/// Whether the picture holds frames or pages besides the first, which is all that is kept.
fn has_more_frames(bytes: &[u8], source: ImageFormat) -> bool {
    match source {
        ImageFormat::Gif => true,
        ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
            .is_ok_and(|decoder| decoder.has_animation()),
        ImageFormat::Png => image::codecs::png::PngDecoder::new(Cursor::new(bytes))
            .and_then(|decoder| decoder.is_apng())
            .unwrap_or(false),
        ImageFormat::Tiff => tiff::decoder::Decoder::new(Cursor::new(bytes))
            .is_ok_and(|decoder| decoder.more_images()),
        _ => false,
    }
}

/// Whether a JPEG carries an XMP or IPTC segment.
fn has_jpeg_text_metadata(jpeg: &[u8]) -> bool {
    let mut rest = jpeg.get(2..).unwrap_or_default();
    while let [0xFF, marker, high, low, tail @ ..] = rest {
        // Image data starts here; no further headers follow.
        if *marker == 0xDA {
            break;
        }
        let length = usize::from(u16::from_be_bytes([*high, *low])).saturating_sub(2);
        let Some(payload) = tail.get(..length) else {
            break;
        };
        if (*marker == 0xE1 && payload.starts_with(b"http://ns.adobe.com/xap/1.0/"))
            || (*marker == 0xED && payload.starts_with(b"Photoshop 3.0"))
        {
            return true;
        }
        rest = &tail[length..];
    }
    false
}

fn validate(plan: &ImagePlan) -> Result<(), ImageBatchError> {
    let valid_size = plan.resize.is_none_or(|resize| match resize.to {
        ResizeTo::LongestSide(value) | ResizeTo::Width(value) | ResizeTo::Height(value) => {
            (1..=MAX_SIDE).contains(&value)
        }
        ResizeTo::Percent(value) => (1..=1_000).contains(&value),
    });
    if valid_size && (1..=100).contains(&plan.quality) {
        Ok(())
    } else {
        Err(ImageBatchError::InvalidValue)
    }
}

/// The size `resize` gives a picture of `(width, height)`, or `None` to leave it.
fn resized((width, height): (u32, u32), resize: Resize) -> Option<(u32, u32)> {
    let (width_wide, height_wide) = (u64::from(width), u64::from(height));
    let (numerator, denominator) = match resize.to {
        ResizeTo::LongestSide(value) => (u64::from(value), width_wide.max(height_wide)),
        ResizeTo::Width(value) => (u64::from(value), width_wide),
        ResizeTo::Height(value) => (u64::from(value), height_wide),
        ResizeTo::Percent(value) => (u64::from(value), 100),
    };
    if denominator == 0 || (resize.only_shrink && numerator >= denominator) {
        return None;
    }
    let scale = |side: u64| {
        let scaled = (side * numerator + denominator / 2) / denominator;
        u32::try_from(scaled.clamp(1, u64::from(MAX_SIDE))).unwrap_or(MAX_SIDE)
    };
    Some((scale(width_wide), scale(height_wide)))
}

fn swaps_sides(orientation: Orientation) -> bool {
    orientation.to_exif() >= 5
}

fn turn_as_orientation(turn: Turn) -> Orientation {
    match turn {
        Turn::Clockwise => Orientation::Rotate90,
        Turn::Half => Orientation::Rotate180,
        Turn::Anticlockwise => Orientation::Rotate270,
        Turn::FlipHorizontal => Orientation::FlipHorizontal,
        Turn::FlipVertical => Orientation::FlipVertical,
    }
}

/// The EXIF orientation that shows a picture stored under `current` turned by `turn`.
fn turned_orientation(current: u8, turn: Turn) -> u8 {
    // Each value is "mirror left-right, then rotate clockwise by n quarters".
    const VALUES: [(bool, u8); 8] = [
        (false, 0),
        (true, 0),
        (false, 2),
        (true, 2),
        (true, 3),
        (false, 1),
        (true, 1),
        (false, 3),
    ];
    let (mirrored, quarters) = VALUES
        .get(usize::from(current.saturating_sub(1)))
        .copied()
        .unwrap_or((false, 0));
    let next = match turn {
        Turn::Clockwise => (mirrored, (quarters + 1) % 4),
        Turn::Half => (mirrored, (quarters + 2) % 4),
        Turn::Anticlockwise => (mirrored, (quarters + 3) % 4),
        Turn::FlipHorizontal => (!mirrored, (4 - quarters) % 4),
        Turn::FlipVertical => (!mirrored, (6 - quarters) % 4),
    };
    (1..=8)
        .zip(VALUES)
        .find_map(|(value, candidate)| (candidate == next).then_some(value))
        .unwrap_or(1)
}

/// The lossless path. `None` when this format cannot express the change in its metadata.
fn rewrite_metadata(
    bytes: &[u8],
    plan: &ImagePlan,
    orientation: Orientation,
    format: Option<OutputFormat>,
) -> Result<Option<TransformedImage>, ImageBatchError> {
    let Some(format) = format else {
        return Ok(None);
    };
    let allowed = editable_fields(crate::image_tags::detect_format(bytes));
    let mut edit = ImageEdit::default();
    if let Some(turn) = plan.turn {
        if !allowed.contains(&EditableField::Orientation) {
            return Ok(None);
        }
        edit.orientation = Change::Set(turned_orientation(orientation.to_exif(), turn));
    }
    let kept = match &plan.metadata {
        MetadataPolicy::Keep => None,
        MetadataPolicy::RemoveLocation if allowed.contains(&EditableField::Gps) => {
            edit.remove_location = true;
            None
        }
        MetadataPolicy::RemoveLocation => return Ok(None),
        MetadataPolicy::Strip(kept) if !allowed.is_empty() => Some(kept),
        MetadataPolicy::Strip(_) => return Ok(None),
    };
    if edit == ImageEdit::default() && kept.is_none() {
        return Ok(None);
    }
    let failed =
        |error: crate::image_edit::ImageEditError| ImageBatchError::Encode(error.to_string());
    let mut output = bytes.to_vec();
    let mut notes = Vec::new();
    if let Some(kept) = kept {
        let stripped = ImageEdit {
            remove_all: true,
            ..ImageEdit::default()
        };
        output = apply_image_edit(&output, &stripped).map_err(failed)?;
        let restore = kept_values(bytes, kept);
        if restore != ImageEdit::default() {
            match apply_image_edit(&output, &restore) {
                Ok(restored) => output = restored,
                Err(_) => notes.push(ImageNote::MetadataNotCarried),
            }
        }
    }
    if edit != ImageEdit::default() {
        output = apply_image_edit(&output, &edit).map_err(failed)?;
    }
    Ok(Some(TransformedImage {
        bytes: output,
        extension: format.extension(),
        reencoded: false,
        notes,
    }))
}

/// An edit that puts the kept fields of `original` back.
fn kept_values(original: &[u8], kept: &[KeptField]) -> ImageEdit {
    let exif = exif::Reader::new()
        .read_from_container(&mut Cursor::new(original))
        .ok();
    let text = |tag| {
        let field = exif.as_ref()?.get_field(tag, exif::In::PRIMARY)?;
        let exif::Value::Ascii(values) = &field.value else {
            return None;
        };
        let value = String::from_utf8_lossy(values.first()?).trim().to_owned();
        (!value.is_empty()).then_some(value)
    };
    let mut edit = ImageEdit::default();
    for field in kept {
        match field {
            KeptField::Copyright => {
                if let Some(value) = text(exif::Tag::Copyright) {
                    edit.copyright = Change::Set(value);
                }
            }
            KeptField::Author => {
                if let Some(value) = text(exif::Tag::Artist) {
                    edit.author = Change::Set(value);
                }
            }
            KeptField::DateTaken => {
                if let Some(value) = crate::photo::read_photo_info(original).date_taken {
                    edit.date_taken = Change::Set(value);
                }
            }
        }
    }
    edit
}

fn encode(
    picture: &DynamicImage,
    format: OutputFormat,
    quality: u8,
    profile: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
) -> Result<Vec<u8>, ImageBatchError> {
    let failed = |error: image::ImageError| ImageBatchError::Encode(error.to_string());
    let mut output = Vec::new();
    match format {
        OutputFormat::Jpeg => {
            let mut encoder = JpegEncoder::new_with_quality(&mut output, quality);
            if let Some(profile) = profile {
                let _ = encoder.set_icc_profile(profile);
            }
            if let Some(exif) = exif {
                let _ = encoder.set_exif_metadata(exif);
            }
            // JPEG has no transparency and no 16 bits.
            let flat = if picture.color().has_color() {
                DynamicImage::ImageRgb8(picture.to_rgb8())
            } else {
                DynamicImage::ImageLuma8(picture.to_luma8())
            };
            flat.write_with_encoder(encoder).map_err(failed)?;
        }
        OutputFormat::Png => {
            let mut encoder = PngEncoder::new(&mut output);
            if let Some(profile) = profile {
                let _ = encoder.set_icc_profile(profile);
            }
            if let Some(exif) = exif {
                let _ = encoder.set_exif_metadata(exif);
            }
            picture.write_with_encoder(encoder).map_err(failed)?;
        }
        OutputFormat::Webp => {
            let mut encoder = WebPEncoder::new_lossless(&mut output);
            if let Some(profile) = profile {
                let _ = encoder.set_icc_profile(profile);
            }
            if let Some(exif) = exif {
                let _ = encoder.set_exif_metadata(exif);
            }
            let supported = if picture.color().has_alpha() {
                DynamicImage::ImageRgba8(picture.to_rgba8())
            } else {
                DynamicImage::ImageRgb8(picture.to_rgb8())
            };
            supported.write_with_encoder(encoder).map_err(failed)?;
        }
        OutputFormat::Tiff => {
            let mut cursor = Cursor::new(&mut output);
            picture
                .write_with_encoder(TiffEncoder::new(&mut cursor))
                .map_err(failed)?;
        }
    }
    Ok(output)
}

/// The source's EXIF block as a re-encoded picture may carry it: upright, without the old
/// thumbnail, and without the position when that is to be removed. `None` if it is damaged.
fn scrubbed_exif(mut exif: Vec<u8>, remove_location: bool) -> Option<Vec<u8>> {
    const ORIENTATION: u16 = 0x0112;
    const GPS_POINTER: u16 = 0x8825;
    let little = match exif.get(..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let short = |exif: &[u8], at: usize| -> Option<u16> {
        let bytes = exif.get(at..at + 2)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let long = |exif: &[u8], at: usize| -> Option<usize> {
        let bytes = exif.get(at..at + 4)?.try_into().ok()?;
        let value = if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        };
        usize::try_from(value).ok()
    };
    let first = long(&exif, 4)?;
    let count = usize::from(short(&exif, first)?);
    let end = first + 2 + 12 * count;
    exif.get(first..end + 4)?;
    // No second directory: that is where the thumbnail of the old picture hangs.
    exif[end..end + 4].fill(0);
    let mut position = None;
    for index in 0..count {
        let entry = first + 2 + 12 * index;
        match short(&exif, entry)? {
            ORIENTATION => {
                let upright = if little { [1, 0] } else { [0, 1] };
                exif[entry + 8..entry + 10].copy_from_slice(&upright);
            }
            GPS_POINTER if remove_location => position = Some(entry),
            _ => {}
        }
    }
    let Some(pointer) = position else {
        return Some(exif);
    };
    // Blank the position itself, not only the way to it.
    let directory = long(&exif, pointer + 8)?;
    for index in 0..usize::from(short(&exif, directory)?) {
        let entry = directory + 2 + 12 * index;
        let size = match short(&exif, entry + 2)? {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 => 8,
            _ => return None,
        };
        let length = long(&exif, entry + 4)?.checked_mul(size)?;
        if length > 4 {
            let at = long(&exif, entry + 8)?;
            exif.get_mut(at..at.checked_add(length)?)?.fill(0);
        }
        exif.get_mut(entry..entry + 12)?.fill(0);
    }
    exif.get_mut(directory..directory + 2)?.fill(0);
    // Close the gap the pointer leaves in the first directory.
    exif.copy_within(pointer + 12..end + 4, pointer);
    exif[end - 8..end + 4].fill(0);
    let count = u16::try_from(count - 1).ok()?;
    exif[first..first + 2].copy_from_slice(&if little {
        count.to_le_bytes()
    } else {
        count.to_be_bytes()
    });
    Some(exif)
}

/// Puts what the policy keeps of the source's metadata into a re-encoded picture. `false` when
/// something could not be kept.
fn carry_text_metadata(
    original: &[u8],
    source: ImageFormat,
    output: &mut Vec<u8>,
    target: OutputFormat,
    policy: &MetadataPolicy,
) -> bool {
    let result = match policy {
        MetadataPolicy::Strip(kept) => {
            let restore = kept_values(original, kept);
            if restore == ImageEdit::default() {
                return true;
            }
            apply_image_edit(output, &restore)
        }
        // XMP and IPTC captions are only copied from JPEG to JPEG.
        _ if source != ImageFormat::Jpeg => return true,
        _ if target != OutputFormat::Jpeg => return !has_jpeg_text_metadata(original),
        MetadataPolicy::Keep => copy_jpeg_text_metadata(original, output),
        MetadataPolicy::RemoveLocation => {
            copy_jpeg_text_metadata(original, output).and_then(|copied| {
                let edit = ImageEdit {
                    remove_location: true,
                    ..ImageEdit::default()
                };
                apply_image_edit(&copied, &edit)
            })
        }
    };
    match result {
        Ok(with_metadata) => {
            *output = with_metadata;
            true
        }
        // The picture stays as encoded, which carries no position.
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};
    use little_exif::exif_tag::ExifTag;
    use little_exif::filetype::FileExtension;
    use little_exif::metadata::Metadata;
    use little_exif::rational::uR64;

    use super::*;

    const TURNS: [Turn; 5] = [
        Turn::Clockwise,
        Turn::Half,
        Turn::Anticlockwise,
        Turn::FlipHorizontal,
        Turn::FlipVertical,
    ];

    /// A picture with no symmetry, so every turn and mirroring looks different.
    fn picture(width: u32, height: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
            Rgb([(x * 40) as u8, (y * 40) as u8, ((x + 2 * y) * 10) as u8])
        }))
    }

    fn jpeg_with_tags(width: u32, height: u32) -> Vec<u8> {
        let mut bytes =
            encode(&picture(width, height), OutputFormat::Jpeg, 90, None, None).expect("encode");
        let mut metadata = Metadata::new();
        metadata.set_tag(ExifTag::Copyright("(c) P".to_owned()));
        metadata.set_tag(ExifTag::Model("Camera".to_owned()));
        metadata.set_tag(ExifTag::GPSLatitudeRef("N".to_owned()));
        metadata.set_tag(ExifTag::GPSLatitude(
            [52, 5, 0]
                .map(|value| uR64 {
                    nominator: value,
                    denominator: 1,
                })
                .to_vec(),
        ));
        metadata
            .write_to_vec(&mut bytes, FileExtension::JPEG)
            .expect("tags");
        bytes
    }

    fn exif_tags(bytes: &[u8]) -> Vec<exif::Tag> {
        exif::Reader::new()
            .read_from_container(&mut Cursor::new(bytes))
            .map(|exif| exif.fields().map(|field| field.tag).collect())
            .unwrap_or_default()
    }

    /// The compressed picture data of a JPEG: from the first scan on.
    fn scan(bytes: &[u8]) -> &[u8] {
        let at = bytes
            .windows(2)
            .position(|window| window == [0xFF, 0xDA])
            .expect("scan");
        &bytes[at..]
    }

    fn dimensions(bytes: &[u8]) -> (u32, u32) {
        image::load_from_memory(bytes)
            .map(|picture| (picture.width(), picture.height()))
            .expect("decodes")
    }

    #[test]
    fn a_lossless_orientation_shows_what_turning_the_pixels_would() {
        for start in 1..=8 {
            for turn in TURNS {
                let mut by_pixels = picture(3, 2);
                by_pixels.apply_orientation(Orientation::from_exif(start).expect("start"));
                by_pixels.apply_orientation(turn_as_orientation(turn));

                let mut by_tag = picture(3, 2);
                by_tag.apply_orientation(
                    Orientation::from_exif(turned_orientation(start, turn)).expect("result"),
                );

                assert_eq!(by_tag, by_pixels, "orientation {start}, {turn:?}");
            }
        }
    }

    #[test]
    fn rotating_a_jpeg_leaves_its_picture_data_untouched() {
        let original = jpeg_with_tags(6, 4);
        let plan = ImagePlan {
            turn: Some(Turn::Clockwise),
            ..ImagePlan::default()
        };

        let result = transform_image(&original, &plan).expect("rotate");

        assert!(!result.reencoded);
        assert_eq!(scan(&result.bytes), scan(&original));
        let mut decoder = ImageReader::with_format(Cursor::new(&result.bytes), ImageFormat::Jpeg)
            .into_decoder()
            .expect("decoder");
        assert_eq!(
            decoder.orientation().expect("orientation"),
            Orientation::Rotate90
        );
    }

    #[test]
    fn stripping_keeps_only_what_was_asked_and_the_location_is_gone() {
        let original = jpeg_with_tags(6, 4);
        let plan = ImagePlan {
            metadata: MetadataPolicy::Strip(vec![KeptField::Copyright]),
            ..ImagePlan::default()
        };

        let result = transform_image(&original, &plan).expect("strip");

        let tags = exif_tags(&result.bytes);
        assert!(tags.contains(&exif::Tag::Copyright));
        assert!(!tags.contains(&exif::Tag::Model));
        assert!(!tags.contains(&exif::Tag::GPSLatitude));
        assert_eq!(scan(&result.bytes), scan(&original));
    }

    #[test]
    fn resizing_keeps_the_shape_and_the_metadata_but_the_location() {
        let original = jpeg_with_tags(40, 20);
        let plan = ImagePlan {
            resize: Some(Resize {
                to: ResizeTo::LongestSide(10),
                only_shrink: true,
            }),
            metadata: MetadataPolicy::RemoveLocation,
            ..ImagePlan::default()
        };

        let result = transform_image(&original, &plan).expect("resize");

        assert_eq!(dimensions(&result.bytes), (10, 5));
        let tags = exif_tags(&result.bytes);
        assert!(tags.contains(&exif::Tag::Model));
        assert!(!tags.contains(&exif::Tag::GPSLatitude));
        assert!(result.notes.contains(&ImageNote::Reencoded));
    }

    #[test]
    fn a_converted_picture_keeps_its_camera_but_not_its_position() {
        let plan = ImagePlan {
            format: Some(OutputFormat::Webp),
            metadata: MetadataPolicy::RemoveLocation,
            ..ImagePlan::default()
        };

        let result = transform_image(&jpeg_with_tags(6, 4), &plan).expect("convert");

        let tags = exif_tags(&result.bytes);
        assert!(tags.contains(&exif::Tag::Model), "{tags:?}");
        assert!(!tags.contains(&exif::Tag::GPSLatitude));
        assert!(!result.notes.contains(&ImageNote::MetadataNotCarried));
    }

    #[test]
    fn a_small_picture_is_not_enlarged() {
        let plan = ImagePlan {
            resize: Some(Resize {
                to: ResizeTo::Width(100),
                only_shrink: true,
            }),
            ..ImagePlan::default()
        };

        assert!(matches!(
            transform_image(&jpeg_with_tags(6, 4), &plan),
            Err(ImageBatchError::NothingToDo)
        ));
    }

    #[test]
    fn converts_to_every_output_format() {
        let original = jpeg_with_tags(6, 4);
        for format in [OutputFormat::Png, OutputFormat::Webp, OutputFormat::Tiff] {
            let plan = ImagePlan {
                format: Some(format),
                ..ImagePlan::default()
            };

            let result = transform_image(&original, &plan).expect("convert");

            assert_eq!(result.extension, format.extension());
            assert_eq!(dimensions(&result.bytes), (6, 4), "{format:?}");
        }
    }

    #[test]
    fn a_png_without_orientation_support_is_turned_in_the_pixels() {
        let original = encode(&picture(6, 4), OutputFormat::Png, 85, None, None).expect("encode");
        let plan = ImagePlan {
            turn: Some(Turn::Clockwise),
            ..ImagePlan::default()
        };

        let result = transform_image(&original, &plan).expect("rotate");

        assert_eq!(dimensions(&result.bytes), (4, 6));
    }

    #[test]
    fn refuses_what_is_not_an_image_and_values_out_of_range() {
        assert!(matches!(
            transform_image(b"text", &ImagePlan::default()),
            Err(ImageBatchError::UnsupportedFormat)
        ));
        let plan = ImagePlan {
            quality: 0,
            ..ImagePlan::default()
        };
        assert!(matches!(
            transform_image(&jpeg_with_tags(6, 4), &plan),
            Err(ImageBatchError::InvalidValue)
        ));
    }

    #[test]
    fn a_converted_jpeg_reports_captions_it_could_not_keep() {
        let plain = [0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02];
        let mut captioned = vec![0xFF, 0xD8, 0xFF, 0xED, 0x00, 0x10];
        captioned.extend_from_slice(b"Photoshop 3.0\0");
        captioned.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02]);

        assert!(!has_jpeg_text_metadata(&plain));
        assert!(has_jpeg_text_metadata(&captioned));
    }
}
