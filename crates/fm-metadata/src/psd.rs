//! The composite image of a Photoshop document (PSD and PSB).
//!
//! Photoshop stores the flattened picture after the layers, so layers are skipped by seeking and
//! only the rows needed for the requested size are read. 8 and 16 bit grayscale, indexed, RGB
//! and CMYK are covered; transparency channels are ignored.

use std::io::{self, Read, Seek, SeekFrom};

use image::{DynamicImage, RgbImage};

use crate::bmff::read_array;
use crate::thumbnail::{GeneratedThumbnail, ThumbnailError, ThumbnailSize, encode_tile};

/// Extensions of Photoshop documents (without the leading dot, case-insensitive).
pub const SUPPORTED_PSD_EXTENSIONS: &[&str] = &["psd", "psb"];

/// Whether `extension` is a document [`generate_psd_thumbnail`] will attempt to open.
pub fn is_supported_psd_extension(extension: &str) -> bool {
    let lower = extension.to_ascii_lowercase();
    SUPPORTED_PSD_EXTENSIONS.contains(&lower.as_str())
}

/// Largest dimension Photoshop itself writes (PSB).
const MAX_DIMENSION: u32 = 300_000;
/// Most pixels decoded into memory.
const MAX_OUTPUT_PIXELS: u64 = 100_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Gray,
    Indexed,
    Rgb,
    Cmyk,
}

fn number<R: Read + Seek>(reader: &mut R, offset: u64, width: u64) -> io::Result<u64> {
    let bytes: [u8; 8] = if width == 8 {
        read_array(reader, offset)?
    } else {
        let mut padded = [0; 8];
        padded[4..].copy_from_slice(&read_array::<R, 4>(reader, offset)?);
        padded
    };
    Ok(u64::from_be_bytes(bytes))
}

/// Expands one PackBits row into `out`, stopping when it is full.
fn unpack_bits(mut packed: &[u8], out: &mut Vec<u8>, length: usize) {
    while out.len() < length {
        let Some((&control, rest)) = packed.split_first() else {
            break;
        };
        packed = rest;
        match control as i8 {
            0..=127 => {
                let count = usize::from(control) + 1;
                let Some((literal, rest)) = packed.split_at_checked(count) else {
                    break;
                };
                out.extend_from_slice(literal);
                packed = rest;
            }
            -127..=-1 => {
                let Some((&byte, rest)) = packed.split_first() else {
                    break;
                };
                let count = 257 - usize::from(control);
                out.resize(out.len() + count, byte);
                packed = rest;
            }
            -128 => {}
        }
    }
    out.resize(length, 0);
}

fn composite<R: Read + Seek>(reader: &mut R, max_edge: Option<u32>) -> io::Result<RgbImage> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    let header: [u8; 26] = read_array(reader, 0)?;
    let big = |at: usize| {
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let short = |at: usize| u16::from_be_bytes([header[at], header[at + 1]]);
    let version = short(4);
    let channels = u64::from(short(12));
    let (height, width) = (big(14), big(18));
    let depth = short(22);
    let mode = match short(24) {
        1 | 8 => Mode::Gray,
        2 => Mode::Indexed,
        3 => Mode::Rgb,
        4 => Mode::Cmyk,
        _ => return Err(invalid()),
    };
    let used: u64 = match mode {
        Mode::Gray | Mode::Indexed => 1,
        Mode::Rgb => 3,
        Mode::Cmyk => 4,
    };
    if &header[..4] != b"8BPS"
        || !matches!(version, 1 | 2)
        || !(used..=56).contains(&channels)
        || !matches!(depth, 8 | 16)
        || (mode == Mode::Indexed && depth != 8)
        || !(1..=MAX_DIMENSION).contains(&width)
        || !(1..=MAX_DIMENSION).contains(&height)
    {
        return Err(invalid());
    }

    // Colour mode data (the palette), image resources, then layers and masks.
    let palette_length = number(reader, 26, 4)?;
    let palette: Option<[u8; 768]> = if mode == Mode::Indexed && palette_length == 768 {
        Some(read_array(reader, 30)?)
    } else if mode == Mode::Indexed {
        return Err(invalid());
    } else {
        None
    };
    let mut offset = 30 + palette_length;
    offset += 4 + number(reader, offset, 4)?;
    let wide = if version == 2 { 8 } else { 4 };
    offset = offset
        .checked_add(wide)
        .and_then(|at| at.checked_add(number(reader, offset, wide).ok()?))
        .ok_or_else(invalid)?;
    let compression = u16::from_be_bytes(read_array(reader, offset)?);
    offset += 2;

    // Sample every `step`th pixel, keeping at least twice the tile so scaling still averages.
    let step = max_edge.map_or(1, |edge| {
        (width.max(height) / edge.saturating_mul(2).max(1)).max(1)
    });
    let (out_width, out_height) = (width.div_ceil(step), height.div_ceil(step));
    if u64::from(out_width) * u64::from(out_height) > MAX_OUTPUT_PIXELS {
        return Err(invalid());
    }
    let sample = usize::from(depth / 8);
    let row_length = width as usize * sample;

    // Where each row of the used channels starts, and how long it is stored.
    let rows: Vec<(u64, u64)> = match compression {
        0 => (0..used * u64::from(height))
            .map(|row| (offset + row * row_length as u64, row_length as u64))
            .collect(),
        1 => {
            let count_width: u64 = if version == 2 { 4 } else { 2 };
            let table = channels * u64::from(height) * count_width;
            reader.seek(SeekFrom::Start(offset))?;
            let mut counts = Vec::new();
            reader
                .take(used * u64::from(height) * count_width)
                .read_to_end(&mut counts)?;
            if counts.len() as u64 != used * u64::from(height) * count_width {
                return Err(invalid());
            }
            let mut at = offset + table;
            counts
                .chunks_exact(count_width as usize)
                .map(|count| {
                    let length = count
                        .iter()
                        .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte));
                    let row = (at, length);
                    at += length;
                    row
                })
                .collect()
        }
        _ => return Err(invalid()),
    };

    let mut planes =
        vec![Vec::with_capacity(out_width as usize * out_height as usize); used as usize];
    let mut packed = Vec::new();
    let mut row = Vec::new();
    for (channel, plane) in planes.iter_mut().enumerate() {
        for y in (0..height).step_by(step as usize) {
            let (at, length) = *rows
                .get(channel * height as usize + y as usize)
                .ok_or_else(invalid)?;
            // PackBits grows a row by at most one byte in 128.
            if length > row_length as u64 * 2 + 16 {
                return Err(invalid());
            }
            reader.seek(SeekFrom::Start(at))?;
            packed.clear();
            reader.take(length).read_to_end(&mut packed)?;
            if packed.len() as u64 != length {
                return Err(invalid());
            }
            row.clear();
            if compression == 1 {
                unpack_bits(&packed, &mut row, row_length);
            } else {
                row.extend_from_slice(&packed);
            }
            // The first byte of a 16-bit sample is its high byte.
            plane.extend(
                (0..width)
                    .step_by(step as usize)
                    .map(|x| row[x as usize * sample]),
            );
        }
    }

    Ok(RgbImage::from_fn(out_width, out_height, |x, y| {
        let at = y as usize * out_width as usize + x as usize;
        let value = |channel: usize| planes[channel][at];
        image::Rgb(match mode {
            Mode::Gray => [value(0); 3],
            Mode::Rgb => [value(0), value(1), value(2)],
            Mode::Indexed => palette.map_or([0; 3], |palette| {
                let index = usize::from(value(0));
                [palette[index], palette[256 + index], palette[512 + index]]
            }),
            // Stored inverted: 255 is no ink.
            Mode::Cmyk => [0, 1, 2]
                .map(|channel| (u16::from(value(channel)) * u16::from(value(3)) / 255) as u8),
        })
    }))
}

/// The flattened picture of a PSD or PSB. With `max_edge`, rows and columns are skipped down to
/// about twice that size; without it the picture is decoded in full.
pub fn decode_psd_composite<R: Read + Seek>(
    mut reader: R,
    max_edge: Option<u32>,
) -> Result<DynamicImage, ThumbnailError> {
    composite(&mut reader, max_edge)
        .map(DynamicImage::ImageRgb8)
        .map_err(|_| ThumbnailError::UnsupportedFormat)
}

/// The thumbnail of a PSD or PSB, from its composite image.
pub fn generate_psd_thumbnail<R: Read + Seek>(
    reader: R,
    size: ThumbnailSize,
) -> Result<GeneratedThumbnail, ThumbnailError> {
    let max_edge = size.max_dimension();
    encode_tile(&decode_psd_composite(reader, Some(max_edge))?, max_edge)
}

/// An 8-bit RGB PSD of one colour, raw or `PackBits` compressed, for tests here and in other
/// crates.
#[doc(hidden)]
#[must_use]
pub fn psd_for_tests(width: u32, height: u32, rgb: [u8; 3], rle: bool) -> Vec<u8> {
    let mut out = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&[0, 8, 0, 3]);
    // Empty palette, resources and layers.
    out.extend_from_slice(&[0; 12]);
    out.extend_from_slice(&[0, u8::from(rle)]);
    if rle {
        let runs = width.div_ceil(128);
        for _ in 0..3 * height {
            out.extend_from_slice(&((runs * 2) as u16).to_be_bytes());
        }
        for value in rgb {
            for _ in 0..height {
                let mut left = width;
                while left > 0 {
                    let count = left.min(128);
                    // A run of one is written as a one-byte literal.
                    let control = if count == 1 { 0 } else { (257 - count) as u8 };
                    out.extend_from_slice(&[control, value]);
                    left -= count;
                }
            }
        }
    } else {
        for value in rgb {
            out.resize(out.len() + (width * height) as usize, value);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn raw_and_packed_composites_give_the_same_picture() {
        for rle in [false, true] {
            let file = psd_for_tests(600, 300, [200, 30, 10], rle);
            let full = decode_psd_composite(Cursor::new(&file), None).expect("decode");
            assert_eq!((full.width(), full.height()), (600, 300));
            assert_eq!(full.to_rgb8().get_pixel(599, 299).0, [200, 30, 10]);
            let tile = generate_psd_thumbnail(Cursor::new(&file), ThumbnailSize::Small)
                .expect("thumbnail");
            let tile = image::load_from_memory(&tile.bytes).expect("decode tile");
            assert_eq!((tile.width(), tile.height()), (64, 32), "rle: {rle}");
        }
    }

    #[test]
    fn a_truncated_oversized_or_foreign_file_is_unsupported() {
        let mut truncated = psd_for_tests(64, 64, [1, 2, 3], true);
        truncated.truncate(100);
        let mut huge = psd_for_tests(4, 4, [1, 2, 3], false);
        huge[14..22].copy_from_slice(&[0, 4, 0x93, 0xE0, 0, 4, 0x93, 0xE0]);
        for file in [
            &truncated[..],
            &huge,
            b"8BPS",
            b"not a document at all here",
        ] {
            assert!(decode_psd_composite(Cursor::new(file), None).is_err());
        }
    }
}
