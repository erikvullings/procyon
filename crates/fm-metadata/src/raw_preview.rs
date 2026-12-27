//! The preview JPEG a TIFF-based photo (TIFF, DNG, CR2, NEF, ARW, PEF, ORF, ...) or Fuji RAF
//! carries (task 0500).
//!
//! These files are tens of megabytes of sensor data with one or more JPEG renditions inside.
//! Only the directory entries and the chosen rendition are read, so the source is a seekable
//! reader that may fetch ranges from a remote server.

use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Seek, SeekFrom};

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};

use crate::thumbnail::{GeneratedThumbnail, ThumbnailError, ThumbnailSize};

/// Extensions this module reads previews from (without the leading dot, case-insensitive).
pub const SUPPORTED_RAW_PREVIEW_EXTENSIONS: &[&str] = &[
    "tif", "tiff", "dng", "cr2", "nef", "nrw", "arw", "sr2", "pef", "orf", "raf",
];

/// Whether `extension` is a format [`generate_raw_thumbnail`] will attempt to open.
pub fn is_supported_raw_preview_extension(extension: &str) -> bool {
    let lower = extension.to_ascii_lowercase();
    SUPPORTED_RAW_PREVIEW_EXTENSIONS.contains(&lower.as_str())
}

/// Bounds on what an untrusted file can make this module visit or allocate.
const MAX_DIRECTORIES: usize = 16;
const MAX_ENTRIES: u16 = 512;
const MAX_PREVIEW_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PREVIEW_PIXELS: u64 = 100_000_000;
/// Leading bytes of a candidate that hold its dimensions.
const PROBE_BYTES: u64 = 256 * 1024;

const TAG_COMPRESSION: u16 = 0x0103;
const TAG_STRIP_OFFSETS: u16 = 0x0111;
const TAG_ORIENTATION: u16 = 0x0112;
const TAG_STRIP_BYTE_COUNTS: u16 = 0x0117;
const TAG_SUB_IFDS: u16 = 0x014A;
const TAG_JPEG_OFFSET: u16 = 0x0201;
const TAG_JPEG_LENGTH: u16 = 0x0202;

/// Where an embedded JPEG is.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    offset: u64,
    length: u64,
}

#[derive(Debug, Default)]
struct Found {
    candidates: Vec<Candidate>,
    orientation: Option<Orientation>,
}

#[derive(Clone, Copy)]
struct ByteOrder {
    little: bool,
}

impl ByteOrder {
    fn u16(self, bytes: [u8; 2]) -> u16 {
        if self.little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        }
    }

    fn u32(self, bytes: [u8; 4]) -> u32 {
        if self.little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    }
}

fn read_array<R: Read + Seek, const N: usize>(reader: &mut R, offset: u64) -> io::Result<[u8; N]> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut bytes = [0; N];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn read_up_to<R: Read + Seek>(reader: &mut R, offset: u64, length: u64) -> io::Result<Vec<u8>> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    reader.take(length).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The values of a SHORT or LONG entry (at most 16 of them).
fn values<R: Read + Seek>(
    reader: &mut R,
    order: ByteOrder,
    entry: &[u8; 12],
) -> io::Result<Vec<u32>> {
    let kind = order.u16([entry[2], entry[3]]);
    let count = order.u32([entry[4], entry[5], entry[6], entry[7]]).min(16) as usize;
    let width = match kind {
        3 => 2,
        4 | 13 => 4,
        _ => return Ok(Vec::new()),
    };
    let inline = [entry[8], entry[9], entry[10], entry[11]];
    let data = if count * width <= 4 {
        inline.to_vec()
    } else {
        read_up_to(reader, u64::from(order.u32(inline)), (count * width) as u64)?
    };
    Ok(data
        .chunks_exact(width)
        .take(count)
        .map(|chunk| match *chunk {
            [a, b] => u32::from(order.u16([a, b])),
            [a, b, c, d] => order.u32([a, b, c, d]),
            _ => 0,
        })
        .collect())
}

fn scan_tiff<R: Read + Seek>(reader: &mut R) -> io::Result<Found> {
    let header: [u8; 8] = read_array(reader, 0)?;
    let order = match &header[..2] {
        b"II" => ByteOrder { little: true },
        b"MM" => ByteOrder { little: false },
        _ => return Ok(Found::default()),
    };
    // 42 is TIFF; Olympus ORF writes "RO" or "RS" in its place.
    if !matches!(order.u16([header[2], header[3]]), 42 | 0x4F52 | 0x5352) {
        return Ok(Found::default());
    }
    let mut found = Found::default();
    let mut queue = VecDeque::from([u64::from(
        order.u32([header[4], header[5], header[6], header[7]]),
    )]);
    let mut visited = Vec::new();
    while let Some(directory) = queue.pop_front() {
        if directory == 0 || visited.contains(&directory) || visited.len() >= MAX_DIRECTORIES {
            continue;
        }
        let is_first = visited.is_empty();
        visited.push(directory);
        let count = order.u16(read_array(reader, directory)?).min(MAX_ENTRIES);
        let entries = read_up_to(reader, directory + 2, u64::from(count) * 12 + 4)?;
        let mut jpeg = (None, None);
        let mut strip = (None, None);
        let mut compression = None;
        for entry in entries.as_chunks::<12>().0.iter().take(usize::from(count)) {
            let tag = order.u16([entry[0], entry[1]]);
            let mut single = || -> io::Result<Option<u64>> {
                Ok(match *values(reader, order, entry)? {
                    [value] => Some(u64::from(value)),
                    _ => None,
                })
            };
            match tag {
                TAG_COMPRESSION => compression = single()?,
                TAG_STRIP_OFFSETS => strip.0 = single()?,
                TAG_STRIP_BYTE_COUNTS => strip.1 = single()?,
                TAG_JPEG_OFFSET => jpeg.0 = single()?,
                TAG_JPEG_LENGTH => jpeg.1 = single()?,
                TAG_ORIENTATION if is_first => {
                    found.orientation = single()?
                        .and_then(|value| u8::try_from(value).ok())
                        .and_then(Orientation::from_exif);
                }
                TAG_SUB_IFDS => {
                    queue.extend(values(reader, order, entry)?.into_iter().map(u64::from));
                }
                _ => {}
            }
        }
        if let (Some(offset), Some(length)) = jpeg {
            found.candidates.push(Candidate { offset, length });
        }
        if let (Some(offset), Some(length), Some(6 | 7)) = (strip.0, strip.1, compression) {
            found.candidates.push(Candidate { offset, length });
        }
        let next = usize::from(count) * 12;
        if let Some(bytes) = entries.get(next..next + 4)
            && let Ok(bytes) = <[u8; 4]>::try_from(bytes)
        {
            queue.push_back(u64::from(order.u32(bytes)));
        }
    }
    Ok(found)
}

/// Fuji RAF: a fixed header holding where the camera's own full-size JPEG is.
fn scan_raf<R: Read + Seek>(reader: &mut R) -> io::Result<Found> {
    let offset = u64::from(u32::from_be_bytes(read_array(reader, 84)?));
    let length = u64::from(u32::from_be_bytes(read_array(reader, 88)?));
    Ok(Found {
        candidates: vec![Candidate { offset, length }],
        orientation: None,
    })
}

/// The longest edge of the JPEG at `candidate`; `None` when it is not a JPEG.
fn long_edge<R: Read + Seek>(reader: &mut R, candidate: Candidate) -> Option<u32> {
    let head = read_up_to(reader, candidate.offset, candidate.length.min(PROBE_BYTES)).ok()?;
    if !head.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let (width, height) = ImageReader::with_format(Cursor::new(head), ImageFormat::Jpeg)
        .into_dimensions()
        .ok()?;
    (u64::from(width) * u64::from(height) <= MAX_PREVIEW_PIXELS).then_some(width.max(height))
}

fn decode<R: Read + Seek>(
    reader: &mut R,
    candidate: Candidate,
    orientation: Option<Orientation>,
) -> Option<DynamicImage> {
    let bytes = read_up_to(reader, candidate.offset, candidate.length).ok()?;
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg)
        .into_decoder()
        .ok()?;
    // The photo's orientation applies to its renditions; a RAF's JPEG carries its own.
    let orientation = match orientation {
        Some(orientation) => orientation,
        None => decoder.orientation().ok()?,
    };
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    Some(image)
}

/// The thumbnail of a TIFF-based or RAF photo, from the smallest embedded JPEG that covers
/// `size`, else the largest one (there is nothing else to show).
pub fn generate_raw_thumbnail<R: Read + Seek>(
    mut reader: R,
    size: ThumbnailSize,
) -> Result<GeneratedThumbnail, ThumbnailError> {
    let unsupported = |_| ThumbnailError::UnsupportedFormat;
    let magic: [u8; 15] = read_array(&mut reader, 0).map_err(unsupported)?;
    let found = if &magic == b"FUJIFILMCCD-RAW" {
        scan_raf(&mut reader)
    } else {
        scan_tiff(&mut reader)
    }
    .map_err(unsupported)?;

    let mut candidates: Vec<(u32, Candidate)> = found
        .candidates
        .iter()
        .filter(|candidate| candidate.length <= MAX_PREVIEW_BYTES)
        .filter_map(|candidate| Some((long_edge(&mut reader, *candidate)?, *candidate)))
        .collect();
    let max_edge = size.max_dimension();
    // Big enough first, smallest of those leading; then the rest, largest first.
    candidates.sort_by_key(|(edge, _)| {
        if *edge >= max_edge {
            (0, *edge)
        } else {
            (1, u32::MAX - *edge)
        }
    });
    let image = candidates
        .into_iter()
        // A lossless-JPEG sensor image parses but does not decode: try the next one.
        .find_map(|(_, candidate)| decode(&mut reader, candidate, found.orientation))
        .ok_or(ThumbnailError::UnsupportedFormat)?;

    let thumbnail = image.thumbnail(max_edge, max_edge);
    let mut bytes = Vec::new();
    DynamicImage::ImageRgb8(thumbnail.to_rgb8())
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .map_err(ThumbnailError::Encode)?;
    Ok(GeneratedThumbnail {
        bytes,
        content_type: "image/jpeg",
    })
}

/// A little-endian TIFF with an `IFD0` preview strip (`small`, JPEG-compressed) and a `SubIFD`
/// preview (`large`), the layout of DNG and most RAW files, for tests here and in other crates.
#[doc(hidden)]
#[must_use]
pub fn tiff_with_previews_for_tests(small: &[u8], large: &[u8], orientation: u16) -> Vec<u8> {
    fn entry(out: &mut Vec<u8>, tag: u16, kind: u16, value: u32) {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&1_u32.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }
    // IFD0 at 8 with five entries ends at 8 + 2 + 60 + 4 = 74; the SubIFD with two at 104.
    let sub_ifd = 74_u32;
    let small_at = 104_u32;
    let large_at = small_at + small.len() as u32;
    let mut out = b"II*\0".to_vec();
    out.extend_from_slice(&8_u32.to_le_bytes());
    out.extend_from_slice(&5_u16.to_le_bytes());
    entry(&mut out, TAG_COMPRESSION, 3, 7);
    entry(&mut out, TAG_STRIP_OFFSETS, 4, small_at);
    entry(&mut out, TAG_ORIENTATION, 3, u32::from(orientation));
    entry(&mut out, TAG_STRIP_BYTE_COUNTS, 4, small.len() as u32);
    entry(&mut out, TAG_SUB_IFDS, 4, sub_ifd);
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    entry(&mut out, TAG_JPEG_OFFSET, 4, large_at);
    entry(&mut out, TAG_JPEG_LENGTH, 4, large.len() as u32);
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(small);
    out.extend_from_slice(large);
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

    fn thumbnail(file: &[u8], size: ThumbnailSize) -> image::RgbImage {
        let generated = generate_raw_thumbnail(Cursor::new(file), size).expect("a thumbnail");
        image::load_from_memory(&generated.bytes)
            .expect("decode")
            .to_rgb8()
    }

    fn sample() -> Vec<u8> {
        tiff_with_previews_for_tests(
            &jpeg(160, 120, [255, 0, 0]),
            &jpeg(1024, 768, [0, 0, 255]),
            1,
        )
    }

    #[test]
    fn the_smallest_preview_that_covers_the_tile_is_used() {
        let small = thumbnail(&sample(), ThumbnailSize::Medium);
        assert!(small.get_pixel(5, 5).0[0] > 200, "the 160 px red preview");
        let large = thumbnail(&sample(), ThumbnailSize::Large);
        assert!(large.get_pixel(5, 5).0[2] > 200, "the big blue preview");
        assert_eq!(large.width(), 256);
    }

    #[test]
    fn the_orientation_of_the_photo_is_applied() {
        let file = tiff_with_previews_for_tests(&jpeg(160, 120, [9, 9, 9]), b"junk", 6);
        let image = thumbnail(&file, ThumbnailSize::Medium);
        assert!(image.height() > image.width());
    }

    #[test]
    fn a_preview_smaller_than_the_tile_is_still_better_than_an_icon() {
        let file = tiff_with_previews_for_tests(&jpeg(160, 120, [255, 0, 0]), b"junk", 1);
        assert!(thumbnail(&file, ThumbnailSize::Large).get_pixel(5, 5).0[0] > 200);
    }

    #[test]
    fn a_fuji_raf_gives_its_embedded_jpeg() {
        let preview = jpeg(640, 480, [0, 255, 0]);
        let mut file = b"FUJIFILMCCD-RAW ".to_vec();
        file.resize(84, 0);
        file.extend_from_slice(&92_u32.to_be_bytes());
        file.extend_from_slice(&(preview.len() as u32).to_be_bytes());
        file.extend_from_slice(&preview);
        assert!(thumbnail(&file, ThumbnailSize::Medium).get_pixel(5, 5).0[1] > 200);
    }

    #[test]
    fn a_file_without_a_preview_or_of_another_kind_is_unsupported() {
        for file in [
            &b"II*\0\x08\0\0\0\0\0\0\0\0\0\0"[..],
            &b"not a tiff at all"[..],
            &b"II*\0\xff\xff\xff\xff\0\0\0\0\0\0\0"[..],
        ] {
            assert!(generate_raw_thumbnail(Cursor::new(file), ThumbnailSize::Small).is_err());
        }
    }
}
