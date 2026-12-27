//! The preview JPEG a TIFF-based photo (TIFF, DNG, CR2, NEF, ARW, PEF, ORF, ...), Fuji RAF or
//! Canon CR3 carries (tasks 0500, 0501).
//!
//! These files are tens of megabytes of sensor data with one or more JPEG renditions inside.
//! Only the directory entries and the chosen rendition are read, so the source is a seekable
//! reader that may fetch ranges from a remote server.

use std::collections::VecDeque;
use std::io::{self, Cursor, Read, Seek, SeekFrom};

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};

use crate::bmff::{boxes, find};
use crate::thumbnail::{GeneratedThumbnail, ThumbnailError, ThumbnailSize};

/// Extensions this module reads previews from (without the leading dot, case-insensitive).
pub const SUPPORTED_RAW_PREVIEW_EXTENSIONS: &[&str] = &[
    "tif", "tiff", "dng", "cr2", "cr3", "nef", "nrw", "arw", "sr2", "pef", "orf", "raf",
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

/// Canon's boxes inside `moov`, holding the metadata and the small thumbnail.
const CANON_METADATA: [u8; 16] = [
    0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48,
];
/// Canon's top-level box holding the screen-sized preview.
const CANON_PREVIEW: [u8; 16] = [
    0xea, 0xf4, 0x2b, 0x5e, 0x1c, 0x98, 0x4b, 0x88, 0xb9, 0xfb, 0xb7, 0xdc, 0x40, 0x6e, 0x4d, 0x16,
];
/// Largest metadata block read to learn the orientation.
const MAX_METADATA_BYTES: u64 = 1024 * 1024;

/// The JPEG inside a `THMB` or `PRVW` box, which follows a short header of its own.
fn canon_jpeg<R: Read + Seek>(reader: &mut R, start: u64, end: u64) -> Option<Candidate> {
    let head = read_up_to(reader, start, end.saturating_sub(start).min(32)).ok()?;
    let at = head.windows(2).position(|pair| pair == [0xFF, 0xD8])? as u64;
    Some(Candidate {
        offset: start + at,
        length: end - start - at,
    })
}

/// Canon CR3: an ISO media file with the previews in Canon's own `uuid` boxes. The full-size
/// JPEG is a media track and is not looked for here.
fn scan_cr3<R: Read + Seek>(reader: &mut R) -> io::Result<Found> {
    let length = reader.seek(SeekFrom::End(0))?;
    let mut found = Found::default();
    let mut containers = boxes(reader, 0, length);
    if let Some(movie) = find(&containers, b"moov") {
        containers.extend(boxes(reader, movie.start, movie.end));
    }
    for container in containers.iter().filter(|span| &span.kind == b"uuid") {
        let id: [u8; 16] = read_array(reader, container.start)?;
        // The preview box has eight more bytes before its child.
        let first_child = match id {
            CANON_METADATA => container.start + 16,
            CANON_PREVIEW => container.start + 24,
            _ => continue,
        };
        for child in boxes(reader, first_child, container.end) {
            match &child.kind {
                b"THMB" | b"PRVW" => {
                    found
                        .candidates
                        .extend(canon_jpeg(reader, child.start, child.end));
                }
                // A TIFF directory with the camera's tags, the orientation among them.
                b"CMT1" => {
                    let tiff = child.read(reader, MAX_METADATA_BYTES)?;
                    found.orientation = scan_tiff(&mut Cursor::new(tiff))?.orientation;
                }
                _ => {}
            }
        }
    }
    Ok(found)
}

/// The JPEG thumbnails named by the directories of an EXIF block (a TIFF structure).
pub(crate) fn exif_jpeg_previews(tiff: &[u8]) -> Vec<Vec<u8>> {
    let mut reader = Cursor::new(tiff);
    let Ok(found) = scan_tiff(&mut reader) else {
        return Vec::new();
    };
    found
        .candidates
        .iter()
        .filter(|candidate| candidate.length <= tiff.len() as u64)
        .filter_map(|candidate| read_up_to(&mut reader, candidate.offset, candidate.length).ok())
        .collect()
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
) -> Option<(DynamicImage, Option<Vec<u8>>)> {
    let bytes = read_up_to(reader, candidate.offset, candidate.length).ok()?;
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg)
        .into_decoder()
        .ok()?;
    // The photo's orientation applies to its renditions; a RAF's JPEG carries its own.
    let orientation = match orientation {
        Some(orientation) => orientation,
        None => decoder.orientation().ok()?,
    };
    let icc = decoder.icc_profile().ok().flatten();
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    Some((image, icc))
}

/// Canon keeps the full-size JPEG of a CR3 as the only sample of a media track.
fn cr3_tracks<R: Read + Seek>(reader: &mut R) -> Vec<Candidate> {
    let Ok(length) = reader.seek(SeekFrom::End(0)) else {
        return Vec::new();
    };
    let top = boxes(reader, 0, length);
    let Some(movie) = find(&top, b"moov") else {
        return Vec::new();
    };
    boxes(reader, movie.start, movie.end)
        .into_iter()
        .filter(|child| &child.kind == b"trak")
        .take(MAX_DIRECTORIES)
        .filter_map(|track| {
            let mut span = track;
            for kind in [b"mdia", b"minf", b"stbl"] {
                let children = boxes(reader, span.start, span.end);
                span = find(&children, kind)?;
            }
            let table = boxes(reader, span.start, span.end);
            let sizes = find(&table, b"stsz")?;
            let [_, _, _, _, a, b, c, d, _, _, _, _] =
                read_array::<R, 12>(reader, sizes.start).ok()?;
            let mut length = u32::from_be_bytes([a, b, c, d]);
            if length == 0 {
                length = u32::from_be_bytes(read_array(reader, sizes.start + 12).ok()?);
            }
            // Version and flags, the entry count, then the first chunk.
            let offset = match find(&table, b"co64") {
                Some(chunks) => u64::from_be_bytes(read_array(reader, chunks.start + 8).ok()?),
                None => {
                    let chunks = find(&table, b"stco")?;
                    u64::from(u32::from_be_bytes(
                        read_array(reader, chunks.start + 8).ok()?,
                    ))
                }
            };
            Some(Candidate {
                offset,
                length: u64::from(length),
            })
        })
        .collect()
}

/// The embedded JPEG that suits `max_edge` best, turned upright, with its ICC profile: the
/// smallest covering it, else the largest. With `full_size` the CR3 media track counts too.
fn best_preview<R: Read + Seek>(
    reader: &mut R,
    max_edge: u32,
    full_size: bool,
) -> Result<(DynamicImage, Option<Vec<u8>>), ThumbnailError> {
    let unsupported = |_| ThumbnailError::UnsupportedFormat;
    let magic: [u8; 15] = read_array(reader, 0).map_err(unsupported)?;
    let found = if &magic == b"FUJIFILMCCD-RAW" {
        scan_raf(reader)
    } else if &magic[4..12] == b"ftypcrx " {
        scan_cr3(reader).map(|mut found| {
            if full_size {
                found.candidates.extend(cr3_tracks(reader));
            }
            found
        })
    } else {
        scan_tiff(reader)
    }
    .map_err(unsupported)?;

    let mut candidates: Vec<(u32, Candidate)> = found
        .candidates
        .iter()
        .filter(|candidate| candidate.length <= MAX_PREVIEW_BYTES)
        .filter_map(|candidate| Some((long_edge(reader, *candidate)?, *candidate)))
        .collect();
    // Big enough first, smallest of those leading; then the rest, largest first.
    candidates.sort_by_key(|(edge, _)| {
        if *edge >= max_edge {
            (0, *edge)
        } else {
            (1, u32::MAX - *edge)
        }
    });
    candidates
        .into_iter()
        // A lossless-JPEG sensor image parses but does not decode: try the next one.
        .find_map(|(_, candidate)| decode(reader, candidate, found.orientation))
        .ok_or(ThumbnailError::UnsupportedFormat)
}

/// The preview of a RAW photo for viewing, at least `max_edge` long when one is; `None` asks for
/// the largest the file carries. No demosaicing.
pub(crate) fn decode_raw_preview<R: Read + Seek>(
    mut reader: R,
    max_edge: Option<u32>,
) -> Result<(DynamicImage, Option<Vec<u8>>), ThumbnailError> {
    best_preview(&mut reader, max_edge.unwrap_or(u32::MAX), true)
}

/// The thumbnail of a TIFF-based, RAF or CR3 photo, from the smallest embedded JPEG that covers
/// `size`, else the largest one (there is nothing else to show).
pub fn generate_raw_thumbnail<R: Read + Seek>(
    mut reader: R,
    size: ThumbnailSize,
) -> Result<GeneratedThumbnail, ThumbnailError> {
    let max_edge = size.max_dimension();
    let (image, _) = best_preview(&mut reader, max_edge, false)?;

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

/// A CR3 with a small thumbnail in `moov` and a preview box, for tests here and in other
/// crates. `orientation` is the EXIF value of its `CMT1` block.
#[doc(hidden)]
#[must_use]
pub fn cr3_with_preview_for_tests(small: &[u8], large: &[u8], orientation: u16) -> Vec<u8> {
    use crate::bmff::box_bytes_for_tests as boxed;

    let mut tags = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    tags.extend_from_slice(&u32::from(orientation).to_le_bytes());
    tags.extend_from_slice(&[0; 4]);
    let thumbnail = boxed(b"THMB", &[&[0; 16][..], small].concat());
    let metadata = [&CANON_METADATA[..], &boxed(b"CMT1", &tags), &thumbnail].concat();
    let preview = boxed(b"PRVW", &[&[0; 16][..], large].concat());
    let preview = [&CANON_PREVIEW[..], &[0; 8], &preview].concat();
    [
        boxed(b"ftyp", b"crx \0\0\0\x01crx isom"),
        boxed(b"moov", &boxed(b"uuid", &metadata)),
        boxed(b"uuid", &preview),
    ]
    .concat()
}

/// [`cr3_with_preview_for_tests`] with `full` as the sample of a media track, where a camera
/// keeps its full-size JPEG.
#[doc(hidden)]
#[must_use]
pub fn cr3_with_full_size_for_tests(small: &[u8], large: &[u8], full: &[u8]) -> Vec<u8> {
    use crate::bmff::box_bytes_for_tests as boxed;

    let mut file = cr3_with_preview_for_tests(small, large, 1);
    let data_at = file.len() as u64 + 8;
    file.extend_from_slice(&boxed(b"mdat", full));
    let sizes = [
        &[0; 4][..],
        &(full.len() as u32).to_be_bytes(),
        &1_u32.to_be_bytes(),
    ]
    .concat();
    let chunks = [&[0; 4][..], &1_u32.to_be_bytes(), &data_at.to_be_bytes()].concat();
    let table = [boxed(b"stsz", &sizes), boxed(b"co64", &chunks)].concat();
    let track = boxed(
        b"trak",
        &boxed(b"mdia", &boxed(b"minf", &boxed(b"stbl", &table))),
    );
    // A second `moov` would be ignored, so the track goes into the first one.
    let at = file
        .windows(4)
        .position(|kind| kind == b"moov")
        .expect("a moov box")
        - 4;
    let length = u32::from_be_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]) as usize;
    let grown = (length + track.len()) as u32;
    file[at..at + 4].copy_from_slice(&grown.to_be_bytes());
    let shift = track.len() as u64;
    let mut out = file[..at + length].to_vec();
    out.extend_from_slice(&track);
    out.extend_from_slice(&file[at + length..]);
    // The data moved by the size of the track.
    let pointer = out
        .windows(4)
        .position(|kind| kind == b"co64")
        .expect("a co64 box")
        + 12;
    out[pointer..pointer + 8].copy_from_slice(&(data_at + shift).to_be_bytes());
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
    fn a_canon_cr3_gives_the_preview_that_fits_turned_upright() {
        let file = cr3_with_preview_for_tests(
            &jpeg(160, 120, [255, 0, 0]),
            &jpeg(1024, 768, [0, 0, 255]),
            6,
        );
        let small = thumbnail(&file, ThumbnailSize::Medium);
        assert!(small.get_pixel(5, 5).0[0] > 200, "the thumbnail box");
        let large = thumbnail(&file, ThumbnailSize::Large);
        assert!(large.get_pixel(5, 5).0[2] > 200, "the preview box");
        assert_eq!((large.width(), large.height()), (192, 256));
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
