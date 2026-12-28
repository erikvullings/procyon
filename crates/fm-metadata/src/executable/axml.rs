//! The compiled (binary XML) `AndroidManifest.xml` of an `.apk`: a flat run of chunks, read in
//! one pass without recursion.

use super::{ExecutableError, ExecutableInfo, FactField, MAX_TEXT, push};

/// Elements looked at; `manifest`, `uses-sdk` and `application` come first.
const MAX_ELEMENTS: usize = 10_000;
const XML_CHUNK: u16 = 0x0003;
const STRING_POOL: u16 = 0x0001;
const RESOURCE_MAP: u16 = 0x0180;
const START_ELEMENT: u16 = 0x0102;
const UTF8_FLAG: u32 = 0x100;
const TYPE_STRING: u8 = 0x03;
const TYPE_INT_DEC: u8 = 0x10;
const TYPE_INT_HEX: u8 = 0x11;
/// Attribute resource ids, for manifests whose attribute names were stripped.
const KNOWN_ATTRIBUTES: [(u32, &str); 4] = [
    (0x0101_021b, "versionCode"),
    (0x0101_021c, "versionName"),
    (0x0101_020c, "minSdkVersion"),
    (0x0101_0270, "targetSdkVersion"),
];

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn size_at(bytes: &[u8], offset: usize) -> Option<usize> {
    usize::try_from(u32_at(bytes, offset)?).ok()
}

/// Strings are decoded only when asked for, so a huge declared count costs nothing.
struct Strings<'a> {
    chunk: &'a [u8],
}

impl Strings<'_> {
    fn get(&self, index: u32) -> Option<String> {
        let index = usize::try_from(index).ok()?;
        if index >= size_at(self.chunk, 8)? {
            return None;
        }
        let utf8 = u32_at(self.chunk, 16)? & UTF8_FLAG != 0;
        let offsets = usize::from(u16_at(self.chunk, 2)?);
        let start = size_at(self.chunk, 20)?.checked_add(size_at(
            self.chunk,
            offsets.checked_add(index.checked_mul(4)?)?,
        )?)?;
        if utf8 {
            // Two lengths (UTF-16 units, then bytes), each one or two bytes.
            let mut at = start;
            let mut length = 0;
            for _ in 0..2 {
                let first = usize::from(*self.chunk.get(at)?);
                at += 1;
                length = if first & 0x80 == 0 {
                    first
                } else {
                    let second = usize::from(*self.chunk.get(at)?);
                    at += 1;
                    ((first & 0x7f) << 8) | second
                };
            }
            let bytes = self
                .chunk
                .get(at..at.checked_add(length.min(MAX_TEXT * 4))?)?;
            Some(String::from_utf8_lossy(bytes).into_owned())
        } else {
            let mut at = start.checked_add(2)?;
            let mut length = usize::from(u16_at(self.chunk, start)?);
            if length & 0x8000 != 0 {
                length = ((length & 0x7fff) << 16) | usize::from(u16_at(self.chunk, at)?);
                at += 2;
            }
            let bytes = self
                .chunk
                .get(at..at.checked_add(length.min(MAX_TEXT).checked_mul(2)?)?)?;
            let units = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair));
            Some(
                char::decode_utf16(units)
                    .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect(),
            )
        }
    }
}

/// The name and value of every attribute of a start element.
fn attributes(chunk: &[u8], strings: &Strings<'_>, ids: &[u8]) -> Vec<(String, String)> {
    let read = || -> Option<Vec<(String, String)>> {
        let body = usize::from(u16_at(chunk, 2)?);
        let start = body.checked_add(usize::from(u16_at(chunk, body + 8)?))?;
        let size = usize::from(u16_at(chunk, body + 10)?).max(20);
        let count = usize::from(u16_at(chunk, body + 12)?).min(64);
        let mut found = Vec::new();
        for number in 0..count {
            let at = start + number * size;
            let name_index = u32_at(chunk, at + 4)?;
            let data_type = *chunk.get(at + 15)?;
            let data = u32_at(chunk, at + 16)?;
            let resource =
                size_at(chunk, at + 4).and_then(|index| u32_at(ids, 8 + index.checked_mul(4)?));
            let name = KNOWN_ATTRIBUTES
                .iter()
                .find(|(id, _)| Some(*id) == resource)
                .map(|(_, name)| (*name).to_owned())
                .or_else(|| strings.get(name_index));
            let value = match data_type {
                TYPE_STRING => strings.get(data),
                TYPE_INT_DEC | TYPE_INT_HEX => Some(data.to_string()),
                _ => None,
            };
            if let (Some(name), Some(value)) = (name, value) {
                found.push((name, value));
            }
        }
        Some(found)
    };
    read().unwrap_or_default()
}

/// Reads a compiled `AndroidManifest.xml`.
///
/// # Errors
/// It is not binary XML with a `manifest` element.
pub fn read_android_manifest(bytes: &[u8]) -> Result<ExecutableInfo, ExecutableError> {
    if u16_at(bytes, 0) != Some(XML_CHUNK) {
        return Err(ExecutableError::Unreadable);
    }
    let mut offset = usize::from(u16_at(bytes, 2).ok_or(ExecutableError::Unreadable)?);
    let mut strings = Strings { chunk: &[] };
    let mut ids: &[u8] = &[];
    let mut facts = Vec::new();
    let mut manifest = false;
    let mut elements = 0;
    while let (Some(kind), Some(size)) = (u16_at(bytes, offset), size_at(bytes, offset + 4)) {
        // Every chunk is at least its own header, so the walk always moves forward.
        let Some(chunk) = offset
            .checked_add(size)
            .filter(|_| size >= 8)
            .and_then(|end| bytes.get(offset..end))
        else {
            break;
        };
        offset += size;
        match kind {
            STRING_POOL => strings = Strings { chunk },
            RESOURCE_MAP => ids = chunk,
            START_ELEMENT => {
                elements += 1;
                if elements > MAX_ELEMENTS {
                    break;
                }
                let Some(element) = u32_at(chunk, 20).and_then(|index| strings.get(index)) else {
                    continue;
                };
                let wanted: &[(&str, FactField)] = match element.as_str() {
                    "manifest" => {
                        manifest = true;
                        &[
                            ("package", FactField::Identifier),
                            ("versionName", FactField::Version),
                            ("versionCode", FactField::Build),
                        ]
                    }
                    "uses-sdk" => &[
                        ("minSdkVersion", FactField::MinimumSystem),
                        ("targetSdkVersion", FactField::TargetSystem),
                    ],
                    "application" => &[("label", FactField::Name)],
                    _ => continue,
                };
                let found = attributes(chunk, &strings, ids);
                for (name, field) in wanted {
                    let value = found
                        .iter()
                        .find(|(found, _)| found == name)
                        .map(|(_, value)| value.as_str());
                    if !facts.iter().any(|(existing, _)| existing == field) {
                        push(&mut facts, *field, value);
                    }
                }
            }
            _ => {}
        }
    }
    if !manifest {
        return Err(ExecutableError::Unreadable);
    }
    Ok(ExecutableInfo {
        format: "Android package".to_owned(),
        kind: None,
        architectures: Vec::new(),
        facts,
        signed: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_huge_string_is_decoded_only_in_part() {
        for flags in [0, UTF8_FLAG] {
            let mut chunk = vec![0; 32];
            chunk[2] = 28;
            chunk[8] = 1;
            chunk[16..20].copy_from_slice(&flags.to_le_bytes());
            chunk[20] = 32;
            // A length of 0x7fff units, in either encoding's two-byte form.
            if flags == 0 {
                chunk.extend(0x7fff_u16.to_le_bytes());
            } else {
                chunk.extend([0xff, 0xff, 0xff, 0xff]);
            }
            chunk.resize(chunk.len() + 0x10000, b'a');
            let text = Strings { chunk: &chunk }.get(0).expect("string");
            assert!(text.chars().count() <= 4 * MAX_TEXT);
        }
    }
}
