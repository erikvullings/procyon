//! JSON Lines (NDJSON) conversion.
//!
//! A JSON Lines export (a channel or article feed, a log of events) can be
//! arbitrarily large, so unlike every other baseline format it is *streamed*:
//! the source is read through a bounded window, one whole line at a time, and
//! never held in memory. Memory is bounded by the window plus
//! [`MAX_LINE_BYTES`], independent of the file size, and the converter stops
//! reading as soon as an output budget is saturated.
//!
//! Each line is one record. A record becomes one structural unit whose body is
//! its summary and text; its title, channel and publication date go into the
//! unit's section path exactly once, never into the body, so the chunker adds
//! them as context rather than every chunk repeating them in its text. Opaque
//! values (data URIs, long base64 strings such as inline images) are omitted
//! and counted. Lines that cannot be used are skipped and reported as typed
//! warnings carrying their 1-based line number; they never fail the document.
//!
//! Provenance is the record's 1-based line number and byte offset. Neither is
//! derived from a name or path, so chunk fingerprints stay path-free.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};

use serde_json::{Map, Value};

use crate::budget::{BudgetKind, Stop};
use crate::builder::{DocumentBuilder, UnitDraft};
use crate::facets::{FacetValue, UNIX_MS_CUTOFF, parse_facet};
use crate::model::{
    ConversionWarning, FacetType, JsonlFieldMapping, JsonlOrigin, Omission, Provenance,
    RetainedField, SkippedRecordReason, TopLevelBoundary, UnitKind,
};
use crate::text::sanitize;

/// Bytes requested from the source per read.
pub(crate) const WINDOW_BYTES: usize = 1024 * 1024;

/// Longest line that is parsed. A longer line is drained from the stream and
/// reported, so one pathological record cannot exhaust memory.
pub(crate) const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// Content of the stand-in line that a windower writes for a source line that
/// was too long to carry in any window. It keeps line numbers and byte offsets
/// of everything after it exact, and is reported as a too-long line.
pub const JSONL_OVERLONG_LINE_PLACEHOLDER: &[u8] = b"\x1e";

use JSONL_OVERLONG_LINE_PLACEHOLDER as OVERLONG_LINE_PLACEHOLDER;

/// Skipped records itemized individually; the total is always reported.
const MAX_ITEMIZED_SKIPS: usize = 32;

/// Longest value kept for a field that is not a known record field.
const MAX_FALLBACK_VALUE_CHARS: usize = 256;

/// Most unknown fields kept for one record.
const MAX_FALLBACK_FIELDS: usize = 16;

/// Distinct unknown field names remembered for constant suppression.
const MAX_REMEMBERED_FIELDS: usize = 256;

/// Longest title, channel or date kept in a section path element.
const MAX_METADATA_CHARS: usize = 200;
const MAX_FACET_VALUE_CHARS: usize = 512;

/// Strings at least this long that look like base64 are opaque blobs.
const BLOB_MIN_CHARS: usize = 256;

/// Bytes inspected for NUL when deciding that a source is binary.
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

const TITLE_KEYS: &[&str] = &["title", "headline", "subject", "name"];
const SUMMARY_KEYS: &[&str] = &["summary", "abstract", "description", "excerpt"];
const TEXT_KEYS: &[&str] = &["text", "content", "body", "message", "article"];
const DATE_KEYS: &[&str] = &[
    "date",
    "published",
    "pubdate",
    "publishedat",
    "datepublished",
    "publicationdate",
    "createdat",
    "timestamp",
];
const CHANNEL_KEYS: &[&str] = &["channel", "channelname", "source", "feed", "site"];

/// Why a JSON Lines conversion stopped without a document.
#[derive(Debug)]
pub(crate) enum JsonlError {
    /// The source could not be read.
    Read(io::Error),
    /// Cancellation or a hard budget stopped the conversion.
    Stopped(Stop),
    /// The configured mapping would discard or collide with facet content.
    InvalidMapping(String),
    /// The leading bytes contain NUL, so this is not text.
    Binary,
}

impl From<Stop> for JsonlError {
    fn from(stop: Stop) -> Self {
        Self::Stopped(stop)
    }
}

impl From<io::Error> for JsonlError {
    fn from(error: io::Error) -> Self {
        Self::Read(error)
    }
}

/// What a conversion saw, beyond the units it emitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct JsonlStats {
    /// Bytes consumed from the source.
    pub(crate) bytes_read: u64,
    /// Lines that produced a record.
    pub(crate) records: u64,
    /// Non-blank lines that were skipped.
    pub(crate) skipped: u64,
    /// First skipped line, for diagnostics.
    pub(crate) first_skipped_line: Option<u64>,
}

/// Position and shape of one physical line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RawLine {
    /// 1-based line number.
    pub(crate) number: u64,
    /// 0-based byte offset of the line's first byte.
    pub(crate) offset: u64,
    /// Whether the line exceeded the maximum length. Its content is dropped.
    pub(crate) overlong: bool,
}

/// Reads whole lines from a stream through a fixed window.
///
/// A line that straddles a window edge is reassembled; the window only bounds
/// how much is requested from the source at a time. The running line number
/// and byte offset are carried across windows, so positions are always
/// absolute.
pub(crate) struct LineReader<'r> {
    reader: &'r mut dyn Read,
    window: Box<[u8]>,
    start: usize,
    end: usize,
    exhausted: bool,
    upcoming_line: u64,
    next_offset: u64,
    origin_offset: u64,
    max_line_bytes: usize,
}

impl<'r> LineReader<'r> {
    pub(crate) fn new(
        reader: &'r mut dyn Read,
        window_bytes: usize,
        max_line_bytes: usize,
        origin: JsonlOrigin,
    ) -> Self {
        Self {
            reader,
            window: vec![0; window_bytes.max(1)].into_boxed_slice(),
            start: 0,
            end: 0,
            exhausted: false,
            upcoming_line: origin.line,
            next_offset: origin.byte_offset,
            origin_offset: origin.byte_offset,
            max_line_bytes,
        }
    }

    /// 1-based number of the line that will be read next.
    pub(crate) fn upcoming_line(&self) -> u64 {
        self.upcoming_line
    }

    /// Bytes consumed so far.
    pub(crate) fn bytes_read(&self) -> u64 {
        self.next_offset - self.origin_offset
    }

    fn refill(&mut self) -> io::Result<()> {
        loop {
            match self.reader.read(&mut self.window) {
                Ok(0) => {
                    self.exhausted = true;
                    self.start = 0;
                    self.end = 0;
                    return Ok(());
                }
                Ok(read) => {
                    self.start = 0;
                    self.end = read;
                    return Ok(());
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// Reads the next line into `buffer`, without its terminator or a
    /// preceding carriage return. Returns `None` at the end of the stream.
    pub(crate) fn next_line(&mut self, buffer: &mut Vec<u8>) -> io::Result<Option<RawLine>> {
        buffer.clear();
        let mut total = 0_u64;
        let mut overlong = false;
        loop {
            if self.start == self.end {
                if self.exhausted {
                    break;
                }
                self.refill()?;
                continue;
            }
            let available = &self.window[self.start..self.end];
            let (content, consumed, terminated) =
                match available.iter().position(|byte| *byte == b'\n') {
                    Some(index) => (&available[..index], index + 1, true),
                    None => (available, available.len(), false),
                };
            if !overlong {
                if buffer.len() + content.len() > self.max_line_bytes {
                    overlong = true;
                    buffer.clear();
                } else {
                    buffer.extend_from_slice(content);
                }
            }
            self.start += consumed;
            total += consumed as u64;
            if terminated {
                break;
            }
        }
        if total == 0 {
            return Ok(None);
        }
        if buffer.last() == Some(&b'\r') {
            buffer.pop();
        }
        let line = RawLine {
            number: self.upcoming_line,
            offset: self.next_offset,
            overlong,
        };
        self.upcoming_line += 1;
        self.next_offset += total;
        Ok(Some(line))
    }
}

/// Unit body and metadata extracted from one record.
#[derive(Debug, Default, PartialEq, Eq)]
struct Record {
    title: Option<String>,
    channel: Option<String>,
    date: Option<String>,
    reference: Option<String>,
    body: Vec<String>,
    retained: Vec<RetainedField>,
    facets: Vec<(String, FacetValue)>,
    invalid_facets: Vec<(String, u64)>,
    omitted_blobs: u64,
}

/// Version of what a JSON Lines record embeds (title and body; channel, date and URL stay display
/// metadata). It is part of the ingestion signature of every JSONL window, so a change re-embeds
/// those windows and nothing else.
pub const JSONL_EMBEDDING_LAYOUT_VERSION: u32 = 2;

/// Version of the typed facet storage contract. It is part of the ingest
/// signature independently of embedding text so existing JSONL indexes are
/// re-ingested once when facets are introduced.
pub const JSONL_FACET_LAYOUT_VERSION: u32 = 1;

impl Record {
    fn into_draft(self, line: u64, byte_offset: u64) -> Option<UnitDraft> {
        let Self {
            title,
            channel,
            date,
            reference,
            mut body,
            retained,
            facets,
            ..
        } = self;
        let mut title = title;
        if body.is_empty() {
            // A record that is only a title is still worth finding.
            body.push(title.take()?);
        }
        let metadata = [channel, date]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" \u{b7} ");
        let embedded_section_depth = Some(usize::from(title.is_some()));
        let section_path = title
            .into_iter()
            .chain((!metadata.is_empty()).then_some(metadata))
            .chain(reference)
            .collect();
        Some(UnitDraft {
            kind: UnitKind::Paragraph,
            section_path,
            text: body.join("\n\n"),
            facets,
            provenance: Provenance::JsonlRecord {
                line,
                byte_offset,
                retained,
            },
            boundary: TopLevelBoundary::Section(format!("record {line}")),
            source_offset: None,
            embedded_section_depth,
        })
    }
}

/// Lowercases a field name and drops separators, so `published_at`,
/// `publishedAt` and `Published-At` are one key.
fn normalize_key(key: &str) -> String {
    key.chars()
        .filter(|character| !matches!(character, '_' | '-' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether `value` is an opaque binary payload rather than prose.
pub(crate) fn is_opaque_blob(value: &str) -> bool {
    let trimmed = value.trim_start();
    if trimmed
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
    {
        return true;
    }
    if value.chars().count() < BLOB_MIN_CHARS {
        return false;
    }
    let mut total = 0_usize;
    let mut base64 = 0_usize;
    for character in value.chars() {
        total += 1;
        if character.is_ascii_alphanumeric() || matches!(character, '+' | '/' | '=' | '-' | '_') {
            base64 += 1;
        } else if character.is_whitespace() {
            // Prose has spaces; base64 does not (except MIME line breaks).
            if character == ' ' {
                return false;
            }
            total -= 1;
        }
    }
    total > 0 && base64 * 100 >= total * 97
}

/// Civil date for a day count since 1970-01-01 (proleptic Gregorian).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Renders a Unix timestamp (seconds or milliseconds) as `YYYY-MM-DD`.
fn epoch_date(value: i64) -> Option<String> {
    let seconds = if value.unsigned_abs() > UNIX_MS_CUTOFF.unsigned_abs() {
        value / 1_000
    } else {
        value
    };
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    (0..=9_999)
        .contains(&year)
        .then(|| format!("{year:04}-{month:02}-{day:02}"))
}

/// Scalar field value as text.
fn scalar(value: &Value, as_date: bool) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) if as_date => number.as_i64().and_then(epoch_date),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn clean(text: &str, limit: usize) -> Option<String> {
    let sanitized = sanitize(text, 0).text;
    let collapsed = sanitized.split_whitespace().collect::<Vec<_>>().join(" ");
    let value: String = collapsed.chars().take(limit).collect();
    (!value.is_empty()).then_some(value)
}

/// One record field resolved against its alias list.
fn lookup<'a>(entries: &'a [(String, &'a Value)], keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|key| {
        entries
            .iter()
            .find(|(candidate, value)| candidate == key && !value.is_null())
            .map(|(_, value)| *value)
    })
}

/// Remembers the last emitted value of each unknown field so a value that
/// every record repeats is emitted once instead of in every record.
#[derive(Default)]
struct ConstantFilter {
    last: HashMap<String, String>,
}

impl ConstantFilter {
    /// Whether `value` differs from the previous record's value for `key`.
    fn is_new(&mut self, key: &str, value: &str) -> bool {
        if let Some(previous) = self.last.get_mut(key) {
            if previous == value {
                return false;
            }
            value.clone_into(previous);
            return true;
        }
        if self.last.len() < MAX_REMEMBERED_FIELDS {
            self.last.insert(key.to_owned(), value.to_owned());
        }
        true
    }
}

fn extract_record(object: &Map<String, Value>, constants: &mut ConstantFilter) -> Record {
    let entries = object
        .iter()
        .map(|(key, value)| (normalize_key(key), value))
        .collect::<Vec<_>>();
    let mut record = Record::default();

    let text_value = |keys: &[&str], record: &mut Record| -> Option<String> {
        let value = lookup(&entries, keys)?;
        let raw = match value {
            Value::String(text) => Some(text.clone()),
            Value::Array(items) => {
                let parts = items.iter().filter_map(Value::as_str).collect::<Vec<_>>();
                (!parts.is_empty()).then(|| parts.join("\n"))
            }
            _ => None,
        }?;
        if is_opaque_blob(&raw) {
            record.omitted_blobs += 1;
            return None;
        }
        let sanitized = sanitize(&raw, 0).text;
        let trimmed = sanitized.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    };
    let metadata = |keys: &[&str], as_date: bool, record: &mut Record| -> Option<String> {
        let value = lookup(&entries, keys)?;
        let raw = scalar(value, as_date)?;
        if is_opaque_blob(&raw) {
            record.omitted_blobs += 1;
            return None;
        }
        clean(&raw, MAX_METADATA_CHARS)
    };

    record.title = metadata(TITLE_KEYS, false, &mut record);
    record.channel = metadata(CHANNEL_KEYS, false, &mut record);
    record.date = metadata(DATE_KEYS, true, &mut record);
    let summary = text_value(SUMMARY_KEYS, &mut record);
    let text = text_value(TEXT_KEYS, &mut record);
    let known_text = summary.is_some() || text.is_some();
    record.body.extend(summary);
    record.body.extend(text);

    if record.title.is_none() && !known_text {
        let known = [TITLE_KEYS, SUMMARY_KEYS, TEXT_KEYS, DATE_KEYS, CHANNEL_KEYS].concat();
        let mut lines = Vec::new();
        for (key, value) in object {
            if known.contains(&normalize_key(key).as_str()) {
                continue;
            }
            let Some(raw) = value.as_str() else { continue };
            if is_opaque_blob(raw) {
                record.omitted_blobs += 1;
                continue;
            }
            let Some(value) = clean(raw, MAX_FALLBACK_VALUE_CHARS) else {
                continue;
            };
            if raw.chars().count() > MAX_FALLBACK_VALUE_CHARS
                || lines.len() >= MAX_FALLBACK_FIELDS
                || !constants.is_new(key, &value)
            {
                continue;
            }
            lines.push(format!("{key}: {value}"));
        }
        if !lines.is_empty() {
            record.body.push(lines.join("\n"));
        }
    }
    record
}

/// Longest value of an extra key kept in the body.
const MAX_EXTRA_VALUE_CHARS: usize = 512;

/// Follows a key to its value: a top-level key spelled exactly as given wins,
/// otherwise dots descend through nested objects.
fn resolve<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    if let Some(value) = object.get(key) {
        return Some(value);
    }
    let mut parts = key.split('.');
    let mut current = object.get(parts.next()?)?;
    for part in parts {
        current = current.as_object()?.get(part)?;
    }
    Some(current)
}

/// Text of a string, number, boolean or an array of those.
fn flat_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Array(items) => {
            let parts = items.iter().filter_map(flat_text).collect::<Vec<_>>();
            (!parts.is_empty()).then(|| parts.join(", "))
        }
        _ => None,
    }
}

/// Facet output key, source key path and requested type, in stable storage order.
fn facet_specs(mapping: &JsonlFieldMapping) -> Vec<(String, String, FacetType)> {
    let mut specs = Vec::new();
    if let Some(key) = &mapping.date {
        specs.push(("published_at".to_owned(), key.clone(), FacetType::Date));
    }
    if let Some(key) = &mapping.source {
        specs.push(("source".to_owned(), key.clone(), FacetType::Category));
    }
    if let Some(key) = &mapping.reference {
        specs.push(("reference".to_owned(), key.clone(), FacetType::Text));
    }
    for (key, facet_type) in &mapping.facets {
        if let Some((_, _, current_type)) = specs
            .iter_mut()
            .find(|(_, source_key, _)| source_key == key)
        {
            *current_type = *facet_type;
        } else if !specs.iter().any(|(output, _, _)| output == key) {
            specs.push((key.clone(), key.clone(), *facet_type));
        }
    }
    specs
}

fn facet_scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::Array(_) | Value::Object(_) | Value::Null => None,
        _ => flat_text(value),
    }
}

/// Parses a mapped facet without allowing one valid array element to hide an
/// invalid element. The returned error is the number of invalid elements.
fn parse_mapped_facet(value: &Value, facet_type: FacetType) -> Result<FacetValue, usize> {
    let elements = match value {
        Value::Array(items) => items.as_slice(),
        _ => std::slice::from_ref(value),
    };
    if elements.is_empty() {
        return Err(1);
    }
    let mut invalid = 0_usize;
    let mut raw_parts = Vec::with_capacity(elements.len());
    for element in elements {
        let Some(raw) = facet_scalar_text(element) else {
            invalid += 1;
            continue;
        };
        if is_opaque_blob(raw.trim()) || raw.chars().count() > MAX_FACET_VALUE_CHARS {
            invalid += 1;
            continue;
        }
        if parse_facet(element, facet_type).is_none() {
            invalid += 1;
            continue;
        }
        raw_parts.push(raw);
    }
    if invalid > 0 {
        return Err(invalid);
    }
    let is_array = matches!(value, Value::Array(_));
    if is_array && !matches!(facet_type, FacetType::Text | FacetType::Category) {
        return Err(elements.len());
    }
    let raw = if is_array {
        raw_parts.join(" ")
    } else {
        raw_parts.into_iter().next().ok_or(1_usize)?
    };
    if is_opaque_blob(raw.trim()) || raw.chars().count() > MAX_FACET_VALUE_CHARS {
        return Err(1);
    }
    parse_facet(&Value::String(raw), facet_type).ok_or(1_usize)
}

fn extract_facets(
    object: &Map<String, Value>,
    specs: &[(String, String, FacetType)],
    record: &mut Record,
) {
    for (output_key, source_key, facet_type) in specs {
        let Some(value) = resolve(object, source_key) else {
            continue;
        };
        match parse_mapped_facet(value, *facet_type) {
            Ok(value) => record.facets.push((output_key.clone(), value)),
            Err(count) => record
                .invalid_facets
                .push((output_key.clone(), count as u64)),
        }
    }
}

/// Reads a record through an explicit mapping; unmapped keys are ignored.
fn extract_mapped(object: &Map<String, Value>, mapping: &JsonlFieldMapping) -> Record {
    let mut record = Record::default();
    let facet_specs = facet_specs(mapping);
    let metadata = |key: &Option<String>, as_date: bool, record: &mut Record| {
        let value = resolve(object, key.as_deref()?)?;
        let raw = scalar(value, as_date)?;
        if is_opaque_blob(&raw) {
            record.omitted_blobs += 1;
            return None;
        }
        clean(&raw, MAX_METADATA_CHARS)
    };
    record.title = metadata(&mapping.title, false, &mut record);
    record.channel = metadata(&mapping.source, false, &mut record);
    record.date = metadata(&mapping.date, true, &mut record);
    record.reference = metadata(&mapping.reference, false, &mut record);

    for key in &mapping.body {
        let Some(value) = resolve(object, key) else {
            continue;
        };
        let raw = match value {
            Value::String(text) => Some(text.clone()),
            Value::Array(items) => {
                let parts = items.iter().filter_map(Value::as_str).collect::<Vec<_>>();
                (!parts.is_empty()).then(|| parts.join("\n"))
            }
            _ => None,
        };
        let Some(raw) = raw else { continue };
        if is_opaque_blob(&raw) {
            record.omitted_blobs += 1;
            continue;
        }
        let sanitized = sanitize(&raw, 0).text;
        let trimmed = sanitized.trim();
        if !trimmed.is_empty() {
            record.body.push(trimmed.to_owned());
        }
    }

    let extras = mapping
        .extra
        .iter()
        .filter_map(|key| {
            let raw = flat_text(resolve(object, key)?)?;
            if is_opaque_blob(&raw) {
                record.omitted_blobs += 1;
                return None;
            }
            Some(format!("{key}: {}", clean(&raw, MAX_EXTRA_VALUE_CHARS)?))
        })
        .collect::<Vec<_>>();
    if !extras.is_empty() {
        record.body.push(extras.join("\n"));
    }
    record.retained = retained_fields(object, &mapping.keep);
    extract_facets(object, &facet_specs, &mut record);
    record
}

/// Most characters of one retained value, and of all retained values of a record. Each passage of
/// the record carries them, so they stay small.
const MAX_RETAINED_VALUE_CHARS: usize = 300;
const MAX_RETAINED_TOTAL_CHARS: usize = 2_000;

/// The values of `keys` for display: scalars as text, lists of scalars joined, anything nested or
/// opaque left out. Never indexed.
fn retained_fields(object: &Map<String, Value>, keys: &[String]) -> Vec<RetainedField> {
    let mut total = 0_usize;
    let mut fields = Vec::new();
    for key in keys {
        let Some(value) = resolve(object, key) else {
            continue;
        };
        let text = match value {
            Value::Array(items) => {
                let parts = items.iter().filter_map(scalar_text).collect::<Vec<_>>();
                (!parts.is_empty()).then(|| parts.join(", "))
            }
            other => scalar_text(other),
        };
        let Some(text) = text else { continue };
        if is_opaque_blob(&text) {
            continue;
        }
        let Some(value) = clean(&text, MAX_RETAINED_VALUE_CHARS) else {
            continue;
        };
        total += key.chars().count() + value.chars().count();
        if total > MAX_RETAINED_TOTAL_CHARS {
            break;
        }
        fields.push(RetainedField {
            key: key.clone(),
            value,
        });
    }
    fields
}

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// Parses one line. `Ok(None)` is a blank line.
fn parse_line(
    content: &[u8],
    constants: &mut ConstantFilter,
    mapping: Option<&JsonlFieldMapping>,
) -> Result<Option<Record>, SkippedRecordReason> {
    let Ok(text) = std::str::from_utf8(content) else {
        return Err(SkippedRecordReason::InvalidUtf8);
    };
    if text.trim().is_empty() {
        return Ok(None);
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(object)) => Ok(Some(match mapping {
            Some(mapping) => extract_mapped(&object, mapping),
            None => extract_record(&object, constants),
        })),
        Ok(_) => Err(SkippedRecordReason::NotAnObject),
        Err(_) => Err(SkippedRecordReason::InvalidJson),
    }
}

/// Treats a wall-clock deadline as the end of the readable prefix rather than
/// a failure of the records already converted.
fn soft_stop(builder: &mut DocumentBuilder<'_, '_>, stop: Stop, line: u64) -> Result<(), Stop> {
    match stop {
        Stop::OverBudget {
            kind: BudgetKind::Time,
            ..
        } => {
            builder.omit(Omission::UnreadablePart {
                detail: format!("the conversion deadline was reached at line {line}"),
            });
            Ok(())
        }
        other => Err(other),
    }
}

/// Converts a JSON Lines stream into one unit per record.
pub(crate) fn convert(
    builder: &mut DocumentBuilder<'_, '_>,
    reader: &mut dyn Read,
    window_bytes: usize,
    origin: JsonlOrigin,
    mapping: Option<&JsonlFieldMapping>,
) -> Result<JsonlStats, JsonlError> {
    if let Some(mapping) = mapping
        && let Err(detail) = mapping.validate()
    {
        return Err(JsonlError::InvalidMapping(detail));
    }
    let mut lines = LineReader::new(reader, window_bytes, MAX_LINE_BYTES, origin);
    let mut buffer = Vec::new();
    let mut constants = ConstantFilter::default();
    let mut stats = JsonlStats::default();
    let mut invalid_facets = BTreeMap::new();
    let mut omitted_blobs = 0_u64;
    let mut first = true;

    loop {
        let line_number = lines.upcoming_line();
        if let Err(stop) = builder.checkpoint() {
            soft_stop(builder, stop, line_number)?;
            break;
        }
        let Some(line) = lines.next_line(&mut buffer)? else {
            break;
        };
        if first {
            first = false;
            if buffer
                .iter()
                .take(BINARY_SNIFF_BYTES)
                .any(|byte| *byte == 0)
            {
                return Err(JsonlError::Binary);
            }
            if line.offset == 0 && buffer.starts_with(b"\xEF\xBB\xBF") {
                buffer.drain(..3);
            }
        }
        let skip = if line.overlong || buffer == OVERLONG_LINE_PLACEHOLDER {
            Some(SkippedRecordReason::LineTooLong)
        } else {
            match parse_line(&buffer, &mut constants, mapping) {
                Ok(None) => None,
                Ok(Some(record)) => {
                    for (key, count) in &record.invalid_facets {
                        *invalid_facets.entry(key.clone()).or_insert(0_u64) += count;
                    }
                    omitted_blobs += record.omitted_blobs;
                    match record.into_draft(line.number, line.offset) {
                        Some(draft) => {
                            match builder.push(draft) {
                                Ok(true) => stats.records += 1,
                                Ok(false) => {}
                                Err(stop) => {
                                    soft_stop(builder, stop, line.number)?;
                                    break;
                                }
                            }
                            if builder.is_saturated() {
                                break;
                            }
                            None
                        }
                        None => Some(SkippedRecordReason::NoTextFields),
                    }
                }
                Err(reason) => Some(reason),
            }
        };
        if let Some(reason) = skip {
            stats.skipped += 1;
            stats.first_skipped_line.get_or_insert(line.number);
            if stats.skipped as usize <= MAX_ITEMIZED_SKIPS {
                builder.warn(ConversionWarning::SkippedRecord {
                    line: line.number,
                    reason,
                });
            }
        }
    }
    stats.bytes_read = lines.bytes_read();
    if stats.skipped > 0 {
        builder.warn(ConversionWarning::SkippedRecords {
            count: stats.skipped,
        });
    }
    if omitted_blobs > 0 {
        builder.warn(ConversionWarning::UnsupportedFeature {
            detail: format!("{omitted_blobs} opaque binary or base64 values were omitted"),
        });
    }
    for (key, count) in invalid_facets {
        builder.warn(ConversionWarning::InvalidFacetValue { key, count });
    }
    Ok(stats)
}

#[cfg(test)]
mod tests;
