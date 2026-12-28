//! The attribute table of a shapefile (dBASE III/IV). Read by hand so that a damaged header cannot
//! make the reader slice or allocate beyond the file.

use serde_json::{Map, Number, Value};

use crate::feature_set::charge_property;

const HEADER_BYTES: usize = 32;
const FIELD_BYTES: usize = 32;
const MAX_FIELDS: usize = 2_048;

struct Field {
    name: String,
    kind: u8,
    start: usize,
    length: usize,
}

/// How text is decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
    /// UTF-8 where valid, otherwise Latin-1: what most files without a `.cpg` use.
    Guess,
    Latin1,
}

impl Encoding {
    /// From the content of a `.cpg` file.
    pub(crate) fn from_cpg(cpg: Option<&[u8]>) -> Self {
        let name = cpg
            .map(|bytes| {
                String::from_utf8_lossy(&bytes[..bytes.len().min(32)]).to_ascii_lowercase()
            })
            .unwrap_or_default();
        if name.contains("1252") || name.contains("8859") || name.contains("latin") {
            Self::Latin1
        } else {
            Self::Guess
        }
    }

    fn decode(self, bytes: &[u8]) -> String {
        if self == Self::Guess
            && let Ok(text) = std::str::from_utf8(bytes)
        {
            return text.to_owned();
        }
        bytes.iter().map(|byte| char::from(*byte)).collect()
    }
}

pub(crate) struct Table<'a> {
    bytes: &'a [u8],
    fields: Vec<Field>,
    header_length: usize,
    record_length: usize,
    encoding: Encoding,
}

impl<'a> Table<'a> {
    /// `None` when the header does not describe a readable table.
    pub(crate) fn open(bytes: &'a [u8], encoding: Encoding) -> Option<Self> {
        let header = bytes.get(..HEADER_BYTES)?;
        let header_length = usize::from(u16::from_le_bytes([header[8], header[9]]));
        let record_length = usize::from(u16::from_le_bytes([header[10], header[11]]));
        if record_length == 0 || header_length > bytes.len() {
            return None;
        }
        let mut fields = Vec::new();
        // The first byte of a record is the deletion flag.
        let mut start = 1;
        let (descriptors, _) = bytes
            .get(HEADER_BYTES..header_length)?
            .as_chunks::<FIELD_BYTES>();
        for field in descriptors {
            if field[0] == 0x0d || fields.len() == MAX_FIELDS {
                break;
            }
            let name = &field[..11];
            let end = name.iter().position(|byte| *byte == 0).unwrap_or(11);
            let length = usize::from(field[16]);
            if start + length > record_length {
                return None;
            }
            fields.push(Field {
                name: encoding.decode(&name[..end]),
                kind: field[11].to_ascii_uppercase(),
                start,
                length,
            });
            start += length;
        }
        Some(Self {
            bytes,
            fields,
            header_length,
            record_length,
            encoding,
        })
    }

    /// The attributes of record `index`; empty when the table is shorter than the shapes.
    pub(crate) fn record(&self, index: usize, budget: &mut usize) -> Map<String, Value> {
        let record = index
            .checked_mul(self.record_length)
            .and_then(|offset| offset.checked_add(self.header_length))
            .and_then(|start| {
                self.bytes
                    .get(start..start.checked_add(self.record_length)?)
            });
        let mut properties = Map::new();
        let Some(record) = record else {
            return properties;
        };
        for field in &self.fields {
            // Memo fields point into a separate file that is not read.
            if field.kind == b'M' {
                continue;
            }
            let value = self.value(field.kind, &record[field.start..field.start + field.length]);
            charge_property(budget, &field.name, &value);
            properties.insert(field.name.clone(), value);
        }
        properties
    }

    fn value(&self, kind: u8, raw: &[u8]) -> Value {
        let text = self.encoding.decode(raw);
        let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        if text.is_empty() {
            return Value::Null;
        }
        match kind {
            b'N' | b'F' => text.parse::<i64>().map(Value::from).unwrap_or_else(|_| {
                text.parse::<f64>()
                    .ok()
                    .and_then(Number::from_f64)
                    .map_or(Value::Null, Value::Number)
            }),
            b'L' => match text {
                "T" | "t" | "Y" | "y" => Value::Bool(true),
                "F" | "f" | "N" | "n" => Value::Bool(false),
                _ => Value::Null,
            },
            b'D' if text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit()) => {
                Value::String(format!("{}-{}-{}", &text[..4], &text[4..6], &text[6..]))
            }
            _ => Value::String(text.to_owned()),
        }
    }
}
