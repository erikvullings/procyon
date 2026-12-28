//! Names and character coverage of a font file, for the specimen preview (task 0520).
//!
//! Reads TrueType/OpenType (including the first face of a collection), WOFF and WOFF2. Only the
//! `name` and `cmap` tables are needed, so WOFF2's transformed `glyf` table is never rebuilt. The
//! input is untrusted: every offset is checked, decompression is capped and the coverage scan
//! covers a fixed range however large the file claims its ranges are.

use std::borrow::Cow;
use std::collections::HashSet;
use std::io::Read;

use ttf_parser::Tag;

/// Largest decompressed table data read from a WOFF or WOFF2 file.
const MAX_DECOMPRESSED_BYTES: u64 = 32 * 1024 * 1024;
/// Code points returned for the glyph grid.
const MAX_CODEPOINTS: usize = 512;
/// The Basic Multilingual Plane and the two supplementary planes with assigned symbols.
const SCANNED: std::ops::Range<u32> = 0x20..0x3_0000;
const MAX_NAME_CHARS: usize = 256;
const MAX_TABLES: usize = 512;

const NAME: Tag = Tag::from_bytes(b"name");
const CMAP: Tag = Tag::from_bytes(b"cmap");

/// What the specimen shows about a font.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontInfo {
    /// Family name, preferring the typographic one.
    pub family: Option<String>,
    /// Style name, such as `Bold Italic`.
    pub style: Option<String>,
    /// Full name.
    pub full_name: Option<String>,
    /// Version string.
    pub version: Option<String>,
    /// The first mapped characters, in order.
    pub codepoints: Vec<u32>,
    /// How many characters the font maps in all.
    pub codepoint_count: u32,
}

/// Why a file could not be read as a font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FontError {
    /// Not a font, or a damaged one.
    #[error("the file is not a readable font")]
    Invalid,
}

/// The `name` and `cmap` tables of a font, whatever its container.
struct Tables<'a> {
    name: Option<Cow<'a, [u8]>>,
    cmap: Option<Cow<'a, [u8]>>,
}

/// Reads the names and character coverage of `data`.
pub fn read_font_info(data: &[u8]) -> Result<FontInfo, FontError> {
    let tables = match data.get(..4) {
        Some(b"wOFF") => woff_tables(data),
        Some(b"wOF2") => woff2_tables(data),
        _ => sfnt_tables(data),
    }
    .ok_or(FontError::Invalid)?;
    if tables.name.is_none() && tables.cmap.is_none() {
        return Err(FontError::Invalid);
    }
    let mut info = FontInfo::default();
    if let Some(name) = tables.name.as_deref() {
        read_names(name, &mut info);
    }
    if let Some(cmap) = tables.cmap.as_deref() {
        read_coverage(cmap, &mut info);
    }
    Ok(info)
}

fn read_names(data: &[u8], info: &mut FontInfo) {
    use ttf_parser::name_id;
    let Some(table) = ttf_parser::name::Table::parse(data) else {
        return;
    };
    let find = |id: u16| {
        let mut fallback = None;
        for name in table.names.into_iter().filter(|name| name.name_id == id) {
            let text = name.to_string().or_else(|| {
                // Macintosh Roman names agree with ASCII where it matters here.
                name.name
                    .is_ascii()
                    .then(|| String::from_utf8_lossy(name.name).into_owned())
            });
            let Some(text) = text.filter(|text| !text.trim().is_empty()) else {
                continue;
            };
            let text: String = text.chars().take(MAX_NAME_CHARS).collect();
            if name.language_id == 0x0409 {
                return Some(text);
            }
            fallback.get_or_insert(text);
        }
        fallback
    };
    info.family = find(name_id::TYPOGRAPHIC_FAMILY).or_else(|| find(name_id::FAMILY));
    info.style = find(name_id::TYPOGRAPHIC_SUBFAMILY).or_else(|| find(name_id::SUBFAMILY));
    info.full_name = find(name_id::FULL_NAME);
    info.version = find(name_id::VERSION);
}

fn read_coverage(data: &[u8], info: &mut FontInfo) {
    let Some(table) = ttf_parser::cmap::Table::parse(data) else {
        return;
    };
    let subtables: Vec<_> = table
        .subtables
        .into_iter()
        .filter(|subtable| subtable.is_unicode())
        .take(8)
        .collect();
    // Probing a fixed range keeps the work bounded; enumerating a subtable's own ranges would not.
    for codepoint in SCANNED {
        if subtables
            .iter()
            .any(|subtable| subtable.glyph_index(codepoint).is_some_and(|id| id.0 != 0))
            && char::from_u32(codepoint).is_some_and(|c| !c.is_control())
        {
            info.codepoint_count += 1;
            if info.codepoints.len() < MAX_CODEPOINTS {
                info.codepoints.push(codepoint);
            }
        }
    }
}

fn sfnt_tables(data: &[u8]) -> Option<Tables<'_>> {
    let face = ttf_parser::RawFace::parse(data, 0).ok()?;
    Some(Tables {
        name: face.table(NAME).map(Cow::Borrowed),
        cmap: face.table(CMAP).map(Cow::Borrowed),
    })
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(offset..offset.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn slice(data: &[u8], offset: u32, length: u32) -> Option<&[u8]> {
    let start = usize::try_from(offset).ok()?;
    data.get(start..start.checked_add(usize::try_from(length).ok()?)?)
}

fn woff_tables(data: &[u8]) -> Option<Tables<'_>> {
    let count = usize::from(u16_at(data, 12)?).min(MAX_TABLES);
    let mut tables = Tables {
        name: None,
        cmap: None,
    };
    let mut seen = HashSet::new();
    let mut total: u64 = 0;
    for index in 0..count {
        let entry = 44 + index * 20;
        let tag = Tag(u32_at(data, entry)?);
        // Repeating a table would inflate it again for every entry.
        if !seen.insert(tag.0) {
            return None;
        }
        if tag != NAME && tag != CMAP {
            continue;
        }
        let compressed = slice(data, u32_at(data, entry + 4)?, u32_at(data, entry + 8)?)?;
        let length = u64::from(u32_at(data, entry + 12)?);
        total += length;
        if total > MAX_DECOMPRESSED_BYTES {
            return None;
        }
        let table = if compressed.len() as u64 == length {
            Cow::Borrowed(compressed)
        } else {
            let mut out = Vec::new();
            flate2::read::ZlibDecoder::new(compressed)
                .take(length)
                .read_to_end(&mut out)
                .ok()?;
            Cow::Owned(out)
        };
        if tag == NAME {
            tables.name = Some(table);
        } else {
            tables.cmap = Some(table);
        }
    }
    Some(tables)
}

/// Table tags WOFF2 stores as an index; only the positions up to `loca` matter here.
const WOFF2_KNOWN: [&[u8; 4]; 12] = [
    b"cmap", b"head", b"hhea", b"hmtx", b"maxp", b"name", b"OS/2", b"post", b"cvt ", b"fpgm",
    b"glyf", b"loca",
];

/// WOFF2's variable-length integer.
fn base128(data: &[u8], offset: &mut usize) -> Option<u32> {
    let mut value: u32 = 0;
    for _ in 0..5 {
        let byte = *data.get(*offset)?;
        *offset += 1;
        if value & 0xfe00_0000 != 0 {
            return None;
        }
        value = (value << 7) | u32::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn woff2_tables(data: &[u8]) -> Option<Tables<'_>> {
    // Collections have an extra directory; they are not previewed.
    if data.get(4..8)? == b"ttcf" {
        return None;
    }
    let count = usize::from(u16_at(data, 12)?);
    if count > MAX_TABLES {
        return None;
    }
    let compressed_length = u32_at(data, 20)?;
    let mut offset = 48;
    let mut position: u64 = 0;
    let (mut name, mut cmap) = (None, None);
    for _ in 0..count {
        let flags = *data.get(offset)?;
        offset += 1;
        let index = usize::from(flags & 0x3f);
        let tag = if index == 0x3f {
            let tag = Tag(u32_at(data, offset)?);
            offset += 4;
            Some(tag)
        } else {
            WOFF2_KNOWN.get(index).map(|tag| Tag::from_bytes(tag))
        };
        let original = base128(data, &mut offset)?;
        let version = flags >> 6;
        // `glyf` and `loca` are transformed at version 0, every other table at any other version.
        let outlines = matches!(index, 10 | 11);
        let length = if (outlines && version != 3) || (!outlines && version != 0) {
            base128(data, &mut offset)?
        } else {
            original
        };
        let range = (position, u64::from(length));
        position += u64::from(length);
        if tag == Some(NAME) && version == 0 {
            name = Some(range);
        } else if tag == Some(CMAP) && version == 0 {
            cmap = Some(range);
        }
    }
    let needed = [name, cmap]
        .into_iter()
        .flatten()
        .map(|(start, length)| start + length)
        .max()?;
    if needed > MAX_DECOMPRESSED_BYTES {
        return None;
    }
    let compressed = slice(data, u32::try_from(offset).ok()?, compressed_length)?;
    let mut stream = Vec::new();
    brotli_decompressor::Decompressor::new(compressed, 4096)
        .take(needed)
        .read_to_end(&mut stream)
        .ok()?;
    let table = |range: Option<(u64, u64)>| -> Option<Cow<'static, [u8]>> {
        let (start, length) = range?;
        let start = usize::try_from(start).ok()?;
        let end = start.checked_add(usize::try_from(length).ok()?)?;
        Some(Cow::Owned(stream.get(start..end)?.to_vec()))
    };
    Some(Tables {
        name: table(name),
        cmap: table(cmap),
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    const TTF: &[u8] = include_bytes!("fixtures/procyon-test.ttf");

    fn tables() -> Vec<([u8; 4], Vec<u8>)> {
        let count = usize::from(u16_at(TTF, 4).expect("count"));
        (0..count)
            .map(|index| {
                let entry = 12 + index * 16;
                let tag: [u8; 4] = TTF[entry..entry + 4].try_into().expect("tag");
                let data = slice(
                    TTF,
                    u32_at(TTF, entry + 8).expect("offset"),
                    u32_at(TTF, entry + 12).expect("length"),
                )
                .expect("table");
                (tag, data.to_vec())
            })
            .collect()
    }

    fn woff() -> Vec<u8> {
        let tables = tables();
        let mut directory = Vec::new();
        let mut body = Vec::new();
        let start = 44 + tables.len() * 20;
        for (tag, data) in &tables {
            let mut encoder =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(data).expect("compress");
            let mut compressed = encoder.finish().expect("finish");
            if compressed.len() >= data.len() {
                compressed = data.clone();
            }
            directory.extend_from_slice(tag);
            for value in [start + body.len(), compressed.len(), data.len(), 0] {
                directory.extend_from_slice(&(value as u32).to_be_bytes());
            }
            body.extend(compressed);
        }
        let mut font = b"wOFF\x00\x01\x00\x00\x00\x00\x00\x00".to_vec();
        font.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        font.resize(44, 0);
        font.extend(directory);
        font.extend(body);
        font
    }

    fn woff2() -> Vec<u8> {
        let mut directory = Vec::new();
        let mut stream = Vec::new();
        for (tag, data) in tables() {
            let known = WOFF2_KNOWN.iter().position(|known| **known == tag);
            // Version 3 means "stored as is" for the outline tables.
            let version = if matches!(known, Some(10 | 11)) { 3 } else { 0 };
            directory.push((version << 6) | known.unwrap_or(0x3f) as u8);
            if known.is_none() {
                directory.extend_from_slice(&tag);
            }
            let length = data.len() as u32;
            assert!(length < 1 << 14);
            if length >= 128 {
                directory.push(0x80 | (length >> 7) as u8);
            }
            directory.push((length & 0x7f) as u8);
            stream.extend(data);
        }
        let mut compressed = Vec::new();
        brotli::CompressorWriter::new(&mut compressed, 4096, 5, 22)
            .write_all(&stream)
            .expect("compress");
        let mut font = b"wOF2\x00\x01\x00\x00\x00\x00\x00\x00".to_vec();
        font.extend_from_slice(&(tables().len() as u16).to_be_bytes());
        font.resize(20, 0);
        font.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
        font.resize(48, 0);
        font.extend(directory);
        font.extend(compressed);
        font
    }

    fn expected() -> FontInfo {
        FontInfo {
            family: Some("Procyon Test".to_owned()),
            style: Some("Regular".to_owned()),
            full_name: Some("Procyon Test Regular".to_owned()),
            version: Some("Version 1.0".to_owned()),
            codepoints: vec![32, 65, 66, 67],
            codepoint_count: 4,
        }
    }

    #[test]
    fn reads_truetype_woff_and_woff2() {
        // The space has no outline but is mapped.
        assert_eq!(read_font_info(TTF), Ok(expected()));
        assert_eq!(read_font_info(&woff()), Ok(expected()));
        assert_eq!(read_font_info(&woff2()), Ok(expected()));
    }

    /// A WOFF whose tables inflate to `length` zero bytes each.
    fn woff_of_zeros(tags: &[&[u8; 4]], length: usize) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&vec![0; length]).expect("compress");
        let compressed = encoder.finish().expect("finish");
        let start = 44 + tags.len() * 20;
        let mut font = b"wOFF\x00\x01\x00\x00\x00\x00\x00\x00".to_vec();
        font.extend_from_slice(&(tags.len() as u16).to_be_bytes());
        font.resize(44, 0);
        for tag in tags {
            font.extend_from_slice(*tag);
            for value in [start, compressed.len(), length, 0] {
                font.extend_from_slice(&(value as u32).to_be_bytes());
            }
        }
        font.extend(compressed);
        font
    }

    #[test]
    fn a_woff_cannot_repeat_tables_or_inflate_without_bound() {
        assert!(woff_tables(&woff_of_zeros(&[b"name", b"cmap"], 1024)).is_some());
        for repeated in [[b"name", b"name"], [b"glyf", b"glyf"]] {
            assert!(woff_tables(&woff_of_zeros(&repeated, 1024)).is_none());
        }
        let large = MAX_DECOMPRESSED_BYTES as usize / 2 + 1;
        assert!(woff_tables(&woff_of_zeros(&[b"name", b"cmap"], large)).is_none());
    }

    #[test]
    fn refuses_what_is_not_a_font() {
        for data in [&b""[..], b"hello world", b"wOFF", b"wOF2\0\0\0\0", b"ttcf"] {
            assert_eq!(read_font_info(data), Err(FontError::Invalid));
        }
    }

    #[test]
    fn damaged_files_never_panic() {
        for font in [TTF.to_vec(), woff(), woff2()] {
            for length in (0..font.len()).step_by(7) {
                let _ = read_font_info(&font[..length]);
            }
            for index in (0..font.len()).step_by(7) {
                let mut damaged = font.clone();
                damaged[index] ^= 0xff;
                let _ = read_font_info(&damaged);
            }
        }
    }
}
