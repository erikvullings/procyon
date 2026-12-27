//! Thumbnails for HEIF containers (HEIC, AVIF) on hosts without a platform decoder.
//!
//! There is no HEVC or AV1 still-image decoder here, so this only finds what the container
//! carries as JPEG: a `jpeg` item (some cameras store their thumbnail that way) or the thumbnail
//! in the `Exif` item. A file with neither keeps its type icon.

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder as _, ImageFormat, ImageReader};

use crate::bmff::{BoxSpan, boxes, find, read_array};
use crate::raw_preview::exif_jpeg_previews;
use crate::thumbnail::{
    GeneratedThumbnail, MAX_DECODED_BYTES, ThumbnailError, ThumbnailSize, encode_tile,
};

/// Extensions of HEIF containers (without the leading dot, case-insensitive).
pub const SUPPORTED_HEIF_EXTENSIONS: &[&str] = &["heic", "heif", "hif", "avif"];

/// Whether `extension` is a container [`generate_heif_thumbnail`] will attempt to open.
pub fn is_supported_heif_extension(extension: &str) -> bool {
    let lower = extension.to_ascii_lowercase();
    SUPPORTED_HEIF_EXTENSIONS.contains(&lower.as_str())
}

/// Largest item, or index box, read from an untrusted file.
const MAX_ITEM_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ITEMS: usize = 4096;
/// Extents of all items together: an index entry can be a few bytes, or none at all.
const MAX_EXTENTS: usize = 16 * 1024;
/// Items read in search of a preview, and the bytes they may hold in all: items can share data.
const MAX_ITEMS_READ: usize = 32;
const MAX_PREVIEW_BYTES_READ: u64 = 48 * 1024 * 1024;
/// Previews held at a time: the best one and a fallback in case it does not decode.
const MAX_CANDIDATES: usize = 2;
/// Thumbnails taken from one `Exif` item.
const MAX_EXIF_PREVIEWS: usize = 4;
const MAX_ROTATIONS: usize = 4096;
const MAX_PREVIEW_PIXELS: u64 = 50_000_000;

/// A big-endian cursor over a box payload; `None` once it runs out.
struct Fields<'a>(&'a [u8]);

impl Fields<'_> {
    fn number(&mut self, width: usize) -> Option<u64> {
        let (head, tail) = self.0.split_at_checked(width)?;
        self.0 = tail;
        (width <= 8).then(|| {
            head.iter()
                .fold(0, |value, byte| (value << 8) | u64::from(*byte))
        })
    }
}

/// Where one item's bytes are.
struct Location {
    item: u64,
    /// `true` when the offsets count from the start of the `idat` box.
    in_idat: bool,
    extents: Vec<(u64, u64)>,
}

fn parse_item_types<R: Read + Seek>(reader: &mut R, info: BoxSpan) -> Vec<(u64, [u8; 4])> {
    let Ok([version]) = read_array::<R, 1>(reader, info.start) else {
        return Vec::new();
    };
    let entries = info.start + if version == 0 { 6 } else { 8 };
    boxes(reader, entries, info.end)
        .into_iter()
        .filter_map(|entry| {
            let [version, _, _, _, rest @ ..] = read_array::<R, 16>(reader, entry.start).ok()?;
            let mut fields = Fields(&rest);
            let id = fields.number(match version {
                2 => 2,
                3 => 4,
                _ => return None,
            })?;
            fields.number(2)?;
            let kind = u32::try_from(fields.number(4)?).ok()?;
            Some((id, kind.to_be_bytes()))
        })
        .collect()
}

fn parse_locations(payload: &[u8]) -> Option<Vec<Location>> {
    let mut fields = Fields(payload);
    let version = fields.number(1)?;
    fields.number(3)?;
    let sizes = fields.number(2)?;
    let width = |shift: u32| ((sizes >> shift) & 0xF) as usize;
    let (offset_size, length_size, base_size) = (width(12), width(8), width(4));
    let index_size = if version == 0 { 0 } else { width(0) };
    // An extent without a length holds nothing to show, and costs no bytes to repeat.
    if length_size == 0 {
        return None;
    }
    let id_size = if version < 2 { 2 } else { 4 };
    let count = fields.number(id_size)?;
    let mut locations = Vec::new();
    let mut total_extents = 0_usize;
    for _ in 0..count.min(MAX_ITEMS as u64) {
        let item = fields.number(id_size)?;
        let method = if version == 0 {
            0
        } else {
            fields.number(2)? & 0xF
        };
        fields.number(2)?;
        let base = fields.number(base_size)?;
        let mut extents = Vec::new();
        let count = usize::try_from(fields.number(2)?).ok()?;
        total_extents = total_extents.checked_add(count)?;
        if total_extents > MAX_EXTENTS {
            return None;
        }
        for _ in 0..count {
            fields.number(index_size)?;
            let offset = fields.number(offset_size)?;
            extents.push((base.checked_add(offset)?, fields.number(length_size)?));
        }
        if method <= 1 {
            locations.push(Location {
                item,
                in_idat: method == 1,
                extents,
            });
        }
    }
    Some(locations)
}

/// The rotation each item asks for: the `irot` properties named by `ipma`.
fn parse_rotations<R: Read + Seek>(reader: &mut R, properties: BoxSpan) -> Vec<(u64, Orientation)> {
    let children = boxes(reader, properties.start, properties.end);
    let Some(container) = find(&children, b"ipco") else {
        return Vec::new();
    };
    let angles: Vec<Option<u8>> = boxes(reader, container.start, container.end)
        .into_iter()
        .map(|property| {
            (&property.kind == b"irot")
                .then(|| read_array::<R, 1>(reader, property.start).ok())
                .flatten()
                .map(|[angle]| angle & 3)
        })
        .collect();
    let mut rotations = Vec::new();
    for associations in children.iter().filter(|child| &child.kind == b"ipma") {
        let Ok(payload) = associations.read(reader, MAX_ITEM_BYTES) else {
            continue;
        };
        let _ = (|| -> Option<()> {
            let mut fields = Fields(&payload);
            let version = fields.number(1)?;
            let flags = fields.number(3)?;
            for _ in 0..fields.number(4)?.min(MAX_ITEMS as u64) {
                let item = fields.number(if version == 0 { 2 } else { 4 })?;
                for _ in 0..fields.number(1)? {
                    let width = if flags & 1 == 1 { 2 } else { 1 };
                    // The top bit marks a property as essential; the rest is a 1-based index.
                    let index = fields.number(width)? & ((1 << (width * 8 - 1)) - 1);
                    let angle = usize::try_from(index)
                        .ok()
                        .and_then(|index| angles.get(index.checked_sub(1)?).copied())
                        .flatten();
                    // `irot` counts quarter turns anticlockwise.
                    let orientation = match angle {
                        Some(1) => Orientation::Rotate270,
                        Some(2) => Orientation::Rotate180,
                        Some(3) => Orientation::Rotate90,
                        _ => continue,
                    };
                    if rotations.len() >= MAX_ROTATIONS {
                        return None;
                    }
                    rotations.push((item, orientation));
                }
            }
            Some(())
        })();
    }
    rotations
}

/// One item's bytes, taken from `budget`; `None` when it is larger than an item or what is left.
fn read_item<R: Read + Seek>(
    reader: &mut R,
    location: &Location,
    idat: Option<BoxSpan>,
    budget: &mut u64,
) -> Option<Vec<u8>> {
    let base = if location.in_idat { idat?.start } else { 0 };
    let total = location
        .extents
        .iter()
        .try_fold(0_u64, |total, (_, length)| {
            (*length > 0).then(|| total.checked_add(*length))?
        })?;
    if total > MAX_ITEM_BYTES {
        return None;
    }
    *budget = budget.checked_sub(total)?;
    let mut bytes = Vec::new();
    for (offset, length) in &location.extents {
        reader
            .seek(SeekFrom::Start(base.checked_add(*offset)?))
            .ok()?;
        reader.take(*length).read_to_end(&mut bytes).ok()?;
    }
    (bytes.len() as u64 == total).then_some(bytes)
}

/// A JPEG found in the file, with its longest edge and the rotation its item asks for.
struct Preview {
    edge: u32,
    bytes: Vec<u8>,
    rotation: Option<Orientation>,
}

/// Keeps the best [`MAX_CANDIDATES`] of the previews seen: the smallest covering `max_edge`,
/// else the largest.
fn keep(best: &mut Vec<Preview>, bytes: Vec<u8>, rotation: Option<Orientation>, max_edge: u32) {
    let Some((width, height)) = dimensions(&bytes) else {
        return;
    };
    best.push(Preview {
        edge: width.max(height),
        bytes,
        rotation,
    });
    best.sort_by_key(|preview| {
        if preview.edge >= max_edge {
            (0, preview.edge)
        } else {
            (1, u32::MAX - preview.edge)
        }
    });
    best.truncate(MAX_CANDIDATES);
}

/// The best JPEG previews of the file for a tile of `max_edge`, best first.
fn previews<R: Read + Seek>(reader: &mut R, max_edge: u32) -> io::Result<Vec<Preview>> {
    let length = reader.seek(SeekFrom::End(0))?;
    let top = boxes(reader, 0, length);
    let Some(meta) = find(&top, b"meta") else {
        return Ok(Vec::new());
    };
    // `meta` is a full box: four bytes of version and flags precede its children.
    let children = boxes(reader, meta.start + 4, meta.end);
    let (Some(info), Some(index)) = (find(&children, b"iinf"), find(&children, b"iloc")) else {
        return Ok(Vec::new());
    };
    let types = parse_item_types(reader, info);
    let locations = parse_locations(&index.read(reader, MAX_ITEM_BYTES)?).unwrap_or_default();
    let rotations = find(&children, b"iprp")
        .map(|properties| parse_rotations(reader, properties))
        .unwrap_or_default();
    let primary = find(&children, b"pitm").and_then(|span| {
        let [version, _, _, _, id @ ..] = read_array::<R, 8>(reader, span.start).ok()?;
        Fields(&id).number(if version == 0 { 2 } else { 4 })
    });
    let rotation_of = |item: Option<u64>| {
        rotations
            .iter()
            .find(|(candidate, _)| Some(*candidate) == item)
            .map(|(_, orientation)| *orientation)
    };
    let idat = find(&children, b"idat");

    let mut found = Vec::new();
    let mut budget = MAX_PREVIEW_BYTES_READ;
    let wanted = types
        .iter()
        .filter(|(_, kind)| kind == b"jpeg" || kind == b"Exif")
        .take(MAX_ITEMS_READ);
    for (item, kind) in wanted {
        let Some(bytes) = locations
            .iter()
            .find(|location| location.item == *item)
            .and_then(|location| read_item(reader, location, idat, &mut budget))
        else {
            continue;
        };
        if kind == b"jpeg" {
            keep(&mut found, bytes, rotation_of(Some(*item)), max_edge);
        } else if let Some(offset) = Fields(&bytes).number(4)
            && let Some(tiff) = usize::try_from(offset)
                .ok()
                .and_then(|offset| bytes.get(offset.checked_add(4)?..))
        {
            // The Exif thumbnail shows the primary picture, so it turns with it.
            for preview in exif_jpeg_previews(tiff).into_iter().take(MAX_EXIF_PREVIEWS) {
                keep(&mut found, preview, rotation_of(primary), max_edge);
            }
        }
    }
    Ok(found)
}

fn dimensions(jpeg: &[u8]) -> Option<(u32, u32)> {
    let (width, height) = ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg)
        .into_dimensions()
        .ok()?;
    let pixels = u64::from(width) * u64::from(height);
    (pixels <= MAX_PREVIEW_PIXELS && pixels * 3 <= MAX_DECODED_BYTES).then_some((width, height))
}

/// The JPEG of a HEIF file that suits `max_edge` best, turned upright, with its ICC profile.
pub(crate) fn decode_heif_preview<R: Read + Seek>(
    mut reader: R,
    max_edge: u32,
) -> Result<(DynamicImage, Option<Vec<u8>>), ThumbnailError> {
    let (mut image, icc, rotation) = previews(&mut reader, max_edge)
        .map_err(|_| ThumbnailError::UnsupportedFormat)?
        .into_iter()
        .find_map(|preview| {
            let mut decoder =
                ImageReader::with_format(Cursor::new(&preview.bytes), ImageFormat::Jpeg)
                    .into_decoder()
                    .ok()?;
            let icc = decoder.icc_profile().ok().flatten();
            let image = DynamicImage::from_decoder(decoder).ok()?;
            Some((image, icc, preview.rotation))
        })
        .ok_or(ThumbnailError::UnsupportedFormat)?;
    if let Some(orientation) = rotation {
        image.apply_orientation(orientation);
    }
    Ok((image, icc))
}

/// The thumbnail of a HEIF file from a JPEG it carries: the smallest covering `size`, else the
/// largest.
pub fn generate_heif_thumbnail<R: Read + Seek>(
    reader: R,
    size: ThumbnailSize,
) -> Result<GeneratedThumbnail, ThumbnailError> {
    let max_edge = size.max_dimension();
    let (image, _) = decode_heif_preview(reader, max_edge)?;
    encode_tile(&image, max_edge)
}

/// A minimal HEIF file holding `jpeg` as a `jpeg` item, or, with `as_exif`, as the thumbnail of
/// an `Exif` item; `rotate` is the item's `irot` quarter turns. For tests here and in other
/// crates.
#[doc(hidden)]
#[must_use]
pub fn heif_with_jpeg_for_tests(jpeg: &[u8], as_exif: bool, rotate: u8) -> Vec<u8> {
    use crate::bmff::box_bytes_for_tests as boxed;

    let (kind, item): (&[u8; 4], Vec<u8>) = if as_exif {
        // IFD0 without entries, then IFD1 pointing at the thumbnail behind it.
        let mut tiff = b"II*\0\x08\0\0\0\0\0\x0e\0\0\0\x02\0".to_vec();
        for (tag, value) in [(0x0201_u16, 44_u32), (0x0202, jpeg.len() as u32)] {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&[4, 0, 1, 0, 0, 0]);
            tiff.extend_from_slice(&value.to_le_bytes());
        }
        tiff.extend_from_slice(&[0; 4]);
        (b"Exif", [&[0, 0, 0, 0][..], &tiff, jpeg].concat())
    } else {
        (b"jpeg", jpeg.to_vec())
    };
    let file_type = boxed(b"ftyp", b"heic\0\0\0\0mif1heic");
    let info = {
        let entry = boxed(
            b"infe",
            &[&[2, 0, 0, 0, 0, 1, 0, 0][..], kind, b"\0"].concat(),
        );
        boxed(b"iinf", &[&[0, 0, 0, 0, 0, 1][..], &entry].concat())
    };
    let primary = boxed(b"pitm", &[0, 0, 0, 0, 0, 1]);
    let properties = {
        let container = boxed(b"ipco", &boxed(b"irot", &[rotate]));
        let associations = boxed(b"ipma", &[0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 1, 0x81]);
        boxed(b"iprp", &[container, associations].concat())
    };
    let meta_with = |offset: u32| {
        // Version 0, 4-byte offsets and lengths, one item with one extent.
        let mut index = vec![0, 0, 0, 0, 0x44, 0, 0, 1, 0, 1, 0, 0, 0, 1];
        index.extend_from_slice(&offset.to_be_bytes());
        index.extend_from_slice(&(item.len() as u32).to_be_bytes());
        let children = [
            primary.clone(),
            info.clone(),
            boxed(b"iloc", &index),
            properties.clone(),
        ]
        .concat();
        boxed(b"meta", &[&[0, 0, 0, 0][..], &children].concat())
    };
    let data_at = (file_type.len() + meta_with(0).len() + 8) as u32;
    [file_type, meta_with(data_at), boxed(b"mdat", &item)].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let image = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            width,
            height,
            image::Rgb([0, 0, 255]),
        ));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
            .expect("encode");
        bytes
    }

    fn size_of_thumbnail(file: &[u8]) -> (u32, u32) {
        let generated =
            generate_heif_thumbnail(Cursor::new(file), ThumbnailSize::Small).expect("thumbnail");
        let decoded = image::load_from_memory(&generated.bytes).expect("decode");
        (decoded.width(), decoded.height())
    }

    #[test]
    fn a_jpeg_item_and_an_exif_thumbnail_are_both_found() {
        for as_exif in [false, true] {
            let file = heif_with_jpeg_for_tests(&jpeg(160, 120), as_exif, 0);
            assert_eq!(size_of_thumbnail(&file), (64, 48), "exif: {as_exif}");
        }
    }

    #[test]
    fn the_rotation_of_the_container_is_applied() {
        let file = heif_with_jpeg_for_tests(&jpeg(160, 120), false, 3);
        assert_eq!(size_of_thumbnail(&file), (48, 64));
    }

    #[test]
    fn a_file_without_a_jpeg_or_a_damaged_one_has_no_thumbnail() {
        let coded = heif_with_jpeg_for_tests(b"hevc data, not a jpeg", false, 0);
        let mut truncated = heif_with_jpeg_for_tests(&jpeg(160, 120), false, 0);
        truncated.truncate(truncated.len() / 2);
        for file in [&coded[..], &truncated, b"not a heif", &[0xFF; 64]] {
            assert!(generate_heif_thumbnail(Cursor::new(file), ThumbnailSize::Small).is_err());
        }
    }

    /// An `iloc` (version 0) of `items` items with `extents` extents each.
    fn index(length_size: u8, items: u16, extents: u16) -> Vec<u8> {
        let mut payload = vec![0, 0, 0, 0, length_size, 0];
        payload.extend_from_slice(&items.to_be_bytes());
        for item in 0..items {
            payload.extend_from_slice(&item.to_be_bytes());
            payload.extend_from_slice(&[0, 0]);
            payload.extend_from_slice(&extents.to_be_bytes());
            payload.resize(
                payload.len() + usize::from(extents) * usize::from(length_size & 0xF),
                1,
            );
        }
        payload
    }

    #[test]
    fn an_index_that_multiplies_out_of_a_few_bytes_is_refused() {
        // Extents that take no bytes to describe.
        assert!(parse_locations(&index(0, 2, 3)).is_none());
        // More extents in all than any picture has.
        assert!(parse_locations(&index(4, 100, 1000)).is_none());
        assert!(parse_locations(&index(4, 4, 8)).is_some());
    }

    /// Counts the bytes handed out.
    struct Counting<'a>(Cursor<&'a [u8]>, u64);

    impl Read for Counting<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let read = self.0.read(buffer)?;
            self.1 += read as u64;
            Ok(read)
        }
    }

    impl Seek for Counting<'_> {
        fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
            self.0.seek(target)
        }
    }

    #[test]
    fn many_items_sharing_one_large_extent_are_not_all_read() {
        use crate::bmff::box_bytes_for_tests as boxed;
        const ITEMS: u16 = 200;
        let data = boxed(b"mdat", &vec![0; 1024 * 1024]);
        let mut entries = vec![0, 0, 0, 0];
        entries.extend_from_slice(&ITEMS.to_be_bytes());
        let mut locations = vec![0, 0, 0, 0, 0x44, 0];
        locations.extend_from_slice(&ITEMS.to_be_bytes());
        for item in 1..=ITEMS {
            let id = item.to_be_bytes();
            entries.extend_from_slice(&boxed(
                b"infe",
                &[&[2, 0, 0, 0], &id[..], b"\0\0jpeg\0"].concat(),
            ));
            locations.extend_from_slice(&id);
            // No data reference, one extent: the payload of the `mdat` at the start.
            locations.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 8, 0, 0x10, 0, 0]);
        }
        let children = [boxed(b"iinf", &entries), boxed(b"iloc", &locations)].concat();
        let meta = boxed(b"meta", &[&[0; 4][..], &children].concat());
        let file = [data, meta].concat();

        let mut reader = Counting(Cursor::new(&file), 0);
        assert!(generate_heif_thumbnail(&mut reader, ThumbnailSize::Small).is_err());
        assert!(reader.1 < 64 * 1024 * 1024, "read {} bytes", reader.1);
    }
}
