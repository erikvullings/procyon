//! Thumbnails from the preview a JPEG carries in its EXIF block (task 0500).
//!
//! Cameras and phones embed a small JPEG (usually 160 px, sometimes much more) in the first few
//! hundred KiB of the file. Reading just that prefix gives a tile without downloading the photo,
//! which is what makes a folder of photos on a NAS or SFTP server scroll.

use std::io::Cursor;

use exif::{In, Reader, Tag};
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};

use crate::thumbnail::{GeneratedThumbnail, ThumbnailError};

/// Bytes at the start of a JPEG that hold its EXIF block (APP1 is limited to 64 KiB, but other
/// segments may come first); generous but still one small range request.
pub const EMBEDDED_PREVIEW_PREFIX_BYTES: usize = 512 * 1024;

/// The thumbnail embedded in the EXIF block of `prefix` (the start of a JPEG), downscaled to
/// `max_edge` and turned upright. `None` when there is none, it is smaller than `max_edge` (the
/// tile would be blurry; the caller reads the whole photo instead), or it cannot be decoded.
#[must_use]
pub fn thumbnail_from_embedded_preview(prefix: &[u8], max_edge: u32) -> Option<GeneratedThumbnail> {
    if !prefix.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let exif = Reader::new()
        .read_from_container(&mut Cursor::new(prefix))
        .ok()?;
    let offset = exif
        .get_field(Tag::JPEGInterchangeFormat, In::THUMBNAIL)?
        .value
        .get_uint(0)? as usize;
    let length = exif
        .get_field(Tag::JPEGInterchangeFormatLength, In::THUMBNAIL)?
        .value
        .get_uint(0)? as usize;
    let embedded = exif.buf().get(offset..offset.checked_add(length)?)?;

    let decoder = ImageReader::with_format(Cursor::new(embedded), ImageFormat::Jpeg)
        .into_decoder()
        .ok()?;
    let (width, height) = decoder.dimensions();
    if width.max(height) < max_edge {
        return None;
    }
    // The orientation belongs to the photo, not to its embedded preview.
    let orientation = exif
        .get_field(Tag::Orientation, In::PRIMARY)
        .and_then(|field| field.value.get_uint(0))
        .and_then(|value| u8::try_from(value).ok())
        .and_then(image::metadata::Orientation::from_exif)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let thumbnail = image.thumbnail(max_edge, max_edge);
    let mut bytes = Vec::new();
    thumbnail
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .map_err(ThumbnailError::Encode)
        .ok()?;
    Some(GeneratedThumbnail {
        bytes,
        content_type: "image/jpeg",
    })
}

/// A JPEG of `main` with `embedded` as the preview in its EXIF block (upright), for tests here
/// and in other crates.
#[doc(hidden)]
#[must_use]
pub fn jpeg_with_embedded_preview_for_tests(main: &[u8], embedded: &[u8]) -> Vec<u8> {
    build(main, embedded, 1)
}

/// A JPEG of `main` whose EXIF block carries `embedded` as its thumbnail.
fn build(main: &[u8], embedded: &[u8], orientation: u16) -> Vec<u8> {
    // Little-endian TIFF: IFD0 with Orientation, IFD1 with the thumbnail offset and length.
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"II*\0");
    tiff.extend_from_slice(&8_u32.to_le_bytes());
    // IFD0 at 8: one entry (12 bytes), count (2) and next-IFD pointer (4): ends at 26.
    tiff.extend_from_slice(&1_u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
    tiff.extend_from_slice(&3_u16.to_le_bytes());
    tiff.extend_from_slice(&1_u32.to_le_bytes());
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&26_u32.to_le_bytes());
    // IFD1 at 26: two entries (24 bytes) + count (2) + next (4): the data starts at 56.
    tiff.extend_from_slice(&2_u16.to_le_bytes());
    tiff.extend_from_slice(&0x0201_u16.to_le_bytes());
    tiff.extend_from_slice(&4_u16.to_le_bytes());
    tiff.extend_from_slice(&1_u32.to_le_bytes());
    tiff.extend_from_slice(&56_u32.to_le_bytes());
    tiff.extend_from_slice(&0x0202_u16.to_le_bytes());
    tiff.extend_from_slice(&4_u16.to_le_bytes());
    tiff.extend_from_slice(&1_u32.to_le_bytes());
    tiff.extend_from_slice(&(embedded.len() as u32).to_le_bytes());
    tiff.extend_from_slice(&0_u32.to_le_bytes());
    tiff.extend_from_slice(embedded);

    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(&tiff);
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(&payload);
    out.extend_from_slice(&main[2..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
        let image =
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(width, height, image::Rgb(rgb)));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .expect("encode");
        bytes
    }

    fn average_color(bytes: &[u8]) -> [u8; 3] {
        let image = image::load_from_memory(bytes).expect("decode").to_rgb8();
        let pixel = image.get_pixel(image.width() / 2, image.height() / 2);
        pixel.0
    }

    #[test]
    fn the_embedded_preview_is_used_instead_of_the_photo() {
        let main = jpeg(800, 600, [0, 0, 255]);
        let embedded = jpeg(160, 120, [255, 0, 0]);
        let file = build(&main, &embedded, 1);

        let thumbnail = thumbnail_from_embedded_preview(&file, 128).expect("a thumbnail");

        let [red, _, blue] = average_color(&thumbnail.bytes);
        assert!(
            red > 200 && blue < 60,
            "it is the red preview, not the blue photo"
        );
    }

    #[test]
    fn the_photos_orientation_is_applied_to_the_preview() {
        let main = jpeg(800, 600, [0, 0, 255]);
        let embedded = jpeg(160, 120, [255, 0, 0]);
        let file = build(&main, &embedded, 6);

        let thumbnail = thumbnail_from_embedded_preview(&file, 128).expect("a thumbnail");

        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode");
        assert!(decoded.height() > decoded.width(), "rotated to portrait");
    }

    #[test]
    fn a_preview_smaller_than_the_tile_is_not_used() {
        let main = jpeg(800, 600, [0, 0, 255]);
        let embedded = jpeg(160, 120, [255, 0, 0]);
        let file = build(&main, &embedded, 1);

        assert!(thumbnail_from_embedded_preview(&file, 256).is_none());
    }

    #[test]
    fn a_photo_without_an_embedded_preview_gives_none() {
        assert!(thumbnail_from_embedded_preview(&jpeg(300, 200, [1, 2, 3]), 128).is_none());
        assert!(thumbnail_from_embedded_preview(b"not a jpeg", 128).is_none());
    }
}
