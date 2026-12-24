//! Looks at the start of a JSON Lines file to help a user choose which keys
//! to index.
//!
//! The inspection is pure: bytes in, key statistics and a suggested
//! [`JsonlFieldMapping`] out. It never reads a path and never sees more than
//! the caller's sample.

use serde_json::{Map, Value};

use crate::formats::jsonl::is_opaque_blob;
use crate::model::JsonlFieldMapping;

/// Most records looked at.
pub const INSPECT_MAX_RECORDS: usize = 200;
/// Most distinct keys reported.
const MAX_KEYS: usize = 200;
/// Deepest nesting followed (`a.b.c` is depth 3).
const MAX_DEPTH: usize = 3;
/// Longest sample value shown.
const SAMPLE_CHARS: usize = 120;

/// What a key's values look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonlValueKind {
    /// Text.
    Text,
    /// A number.
    Number,
    /// `true` / `false`.
    Boolean,
    /// A list of values.
    List,
    /// Encoded binary data (an inline image); never indexable.
    Binary,
    /// Records disagree.
    Mixed,
}

/// One key seen in the sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonlKeyStats {
    /// Dotted key path.
    pub key: String,
    /// Records that have a value for it.
    pub present: u32,
    /// What its values look like.
    pub kind: JsonlValueKind,
    /// Average length in characters of its text values.
    pub average_chars: u32,
    /// First value seen, shortened.
    pub sample: String,
}

/// The result of looking at a sample.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonlInspection {
    /// Records read.
    pub records: u32,
    /// Lines that were not a JSON object.
    pub skipped: u32,
    /// Keys, sorted by name.
    pub keys: Vec<JsonlKeyStats>,
    /// A mapping chosen by key names and value shapes.
    pub suggested: JsonlFieldMapping,
}

struct Accumulator {
    stats: JsonlKeyStats,
    total_chars: u64,
    text_values: u32,
}

/// Inspects the first records of `sample`. A final line that is cut short by
/// the sample's end (`truncated`) is ignored.
#[must_use]
pub fn inspect_jsonl_sample(sample: &[u8], truncated: bool) -> JsonlInspection {
    let mut bytes = sample;
    if truncated {
        bytes = bytes
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(&[][..], |end| &bytes[..end]);
    }
    let text = String::from_utf8_lossy(bytes);
    let mut order: Vec<String> = Vec::new();
    let mut seen: std::collections::HashMap<String, Accumulator> = std::collections::HashMap::new();
    let (mut records, mut skipped) = (0_u32, 0_u32);
    for line in text.lines().map(|line| line.trim_start_matches('\u{feff}')) {
        if line.trim().is_empty() {
            continue;
        }
        if records as usize >= INSPECT_MAX_RECORDS {
            break;
        }
        match serde_json::from_str::<Value>(line) {
            Ok(Value::Object(object)) => {
                records += 1;
                collect(&object, "", 1, &mut order, &mut seen);
            }
            _ => skipped += 1,
        }
    }
    let keys = order
        .into_iter()
        .filter_map(|key| seen.remove(&key))
        .map(|mut accumulator| {
            accumulator.stats.average_chars = u32::try_from(
                accumulator
                    .total_chars
                    .checked_div(u64::from(accumulator.text_values))
                    .unwrap_or(0),
            )
            .unwrap_or(u32::MAX);
            accumulator.stats
        })
        .collect::<Vec<_>>();
    // Alphabetical regardless of whether `serde_json` keeps insertion order in this build
    // (another crate in the graph may enable `preserve_order`).
    let mut keys = keys;
    keys.sort_by(|left, right| left.key.cmp(&right.key));
    let suggested = suggest(&keys, records);
    JsonlInspection {
        records,
        skipped,
        keys,
        suggested,
    }
}

fn collect(
    object: &Map<String, Value>,
    prefix: &str,
    depth: usize,
    order: &mut Vec<String>,
    seen: &mut std::collections::HashMap<String, Accumulator>,
) {
    for (name, value) in object {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        if let Value::Object(nested) = value {
            if depth < MAX_DEPTH {
                collect(nested, &key, depth + 1, order, seen);
            }
            continue;
        }
        let Some((kind, text)) = describe(value) else {
            continue;
        };
        if !seen.contains_key(&key) {
            if order.len() >= MAX_KEYS {
                continue;
            }
            order.push(key.clone());
            seen.insert(
                key.clone(),
                Accumulator {
                    stats: JsonlKeyStats {
                        key: key.clone(),
                        present: 0,
                        kind,
                        average_chars: 0,
                        sample: shorten(&text, kind),
                    },
                    total_chars: 0,
                    text_values: 0,
                },
            );
        }
        let Some(entry) = seen.get_mut(&key) else {
            continue;
        };
        entry.stats.present += 1;
        if entry.stats.kind != kind {
            entry.stats.kind = JsonlValueKind::Mixed;
        }
        if kind == JsonlValueKind::Text || kind == JsonlValueKind::List {
            entry.total_chars += text.chars().count() as u64;
            entry.text_values += 1;
        }
    }
}

fn describe(value: &Value) -> Option<(JsonlValueKind, String)> {
    match value {
        Value::String(text) if text.trim().is_empty() => None,
        Value::String(text) if is_opaque_blob(text) => {
            Some((JsonlValueKind::Binary, String::new()))
        }
        Value::String(text) => Some((JsonlValueKind::Text, text.clone())),
        Value::Number(number) => Some((JsonlValueKind::Number, number.to_string())),
        Value::Bool(flag) => Some((JsonlValueKind::Boolean, flag.to_string())),
        Value::Array(items) => {
            let parts = items
                .iter()
                .filter_map(|item| match item {
                    Value::String(text) => Some(text.clone()),
                    Value::Number(number) => Some(number.to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            (!parts.is_empty()).then(|| (JsonlValueKind::List, parts.join(", ")))
        }
        Value::Null | Value::Object(_) => None,
    }
}

fn shorten(text: &str, kind: JsonlValueKind) -> String {
    if kind == JsonlValueKind::Binary {
        return String::new();
    }
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut value: String = collapsed.chars().take(SAMPLE_CHARS).collect();
    if collapsed.chars().count() > SAMPLE_CHARS {
        value.push('\u{2026}');
    }
    value
}

/// Normalises a path for comparison with the known names.
fn plain(key: &str) -> String {
    key.chars()
        .filter(|character| !matches!(character, '_' | '-' | ' '))
        .flat_map(char::to_lowercase)
        .collect()
}

fn first_of(
    keys: &[JsonlKeyStats],
    names: &[&str],
    accepts: impl Fn(&JsonlKeyStats) -> bool,
) -> Option<String> {
    names.iter().find_map(|name| {
        keys.iter()
            .find(|stats| plain(&stats.key) == *name && accepts(stats))
            .map(|stats| stats.key.clone())
    })
}

fn suggest(keys: &[JsonlKeyStats], records: u32) -> JsonlFieldMapping {
    let usable = |stats: &JsonlKeyStats| {
        stats.kind != JsonlValueKind::Binary && stats.present * 2 >= records.max(1)
    };
    let text = |stats: &JsonlKeyStats| usable(stats) && stats.kind == JsonlValueKind::Text;
    let title = first_of(keys, &["title", "headline", "subject", "name"], text);
    let body = first_of(
        keys,
        &[
            "text",
            "transcript",
            "content",
            "body",
            "article",
            "message",
        ],
        |stats| text(stats) && Some(&stats.key) != title.as_ref(),
    )
    .or_else(|| {
        keys.iter()
            .filter(|stats| text(stats) && Some(&stats.key) != title.as_ref())
            .max_by_key(|stats| stats.average_chars)
            .filter(|stats| stats.average_chars >= 200)
            .map(|stats| stats.key.clone())
    });
    let source = first_of(
        keys,
        &[
            "channel.title",
            "channeltitle",
            "channelname",
            "channel",
            "source",
            "feed",
            "site",
            "author",
        ],
        text,
    );
    let reference = first_of(keys, &["url", "link", "permalink", "uri", "id"], |stats| {
        usable(stats) && matches!(stats.kind, JsonlValueKind::Text | JsonlValueKind::Number)
    });
    let date = first_of(
        keys,
        &[
            "pubdate",
            "published",
            "publishedat",
            "publicationdate",
            "date",
            "createdat",
            "created",
            "timestamp",
        ],
        |stats| {
            usable(stats) && matches!(stats.kind, JsonlValueKind::Text | JsonlValueKind::Number)
        },
    );
    JsonlFieldMapping {
        title,
        body: body.into_iter().collect(),
        source,
        reference,
        date,
        extra: Vec::new(),
        facets: Vec::new(),
        keep: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = concat!(
        r#"{"id":"a1","title":"Eerste","text":"Een lange transcriptie van een video met veel woorden die telt.","url":"https://y.example/1","channel":{"title":"Kanaal","subscribers":10},"pub_date":1764201600,"image":"data:image/png;base64,AAAA","tags":["x","y"],"views":5}"#,
        "\n",
        r#"{"id":"a2","title":"Tweede","text":"Nog een transcriptie.","url":"https://y.example/2","channel":{"title":"Kanaal","subscribers":10},"pub_date":1764201700,"views":9}"#,
        "\n",
        "not json\n",
    );

    #[test]
    fn keys_are_listed_alphabetically_with_nested_paths_kinds_and_samples() {
        let inspection = inspect_jsonl_sample(SAMPLE.as_bytes(), false);
        assert_eq!((inspection.records, inspection.skipped), (2, 1));
        let names = inspection
            .keys
            .iter()
            .map(|k| k.key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "channel.subscribers",
                "channel.title",
                "id",
                "image",
                "pub_date",
                "tags",
                "text",
                "title",
                "url",
                "views"
            ]
        );
        let image = inspection.keys.iter().find(|k| k.key == "image").unwrap();
        assert_eq!(
            (image.kind, image.sample.as_str()),
            (JsonlValueKind::Binary, "")
        );
        let tags = inspection.keys.iter().find(|k| k.key == "tags").unwrap();
        assert_eq!(
            (tags.kind, tags.sample.as_str()),
            (JsonlValueKind::List, "x, y")
        );
        let views = inspection.keys.iter().find(|k| k.key == "views").unwrap();
        assert_eq!((views.kind, views.present), (JsonlValueKind::Number, 2));
    }

    #[test]
    fn the_suggestion_picks_title_body_source_reference_and_date_by_name_and_shape() {
        let suggested = inspect_jsonl_sample(SAMPLE.as_bytes(), false).suggested;
        assert_eq!(suggested.title.as_deref(), Some("title"));
        assert_eq!(suggested.body, ["text"]);
        assert_eq!(suggested.source.as_deref(), Some("channel.title"));
        assert_eq!(suggested.reference.as_deref(), Some("url"));
        assert_eq!(suggested.date.as_deref(), Some("pub_date"));
        assert!(suggested.validate().is_ok());
    }

    #[test]
    fn unknown_names_fall_back_to_the_longest_prose_key_and_a_cut_line_is_dropped() {
        let long = "woord ".repeat(60);
        let source = format!("{{\"zzz\":\"{long}\",\"q\":\"kort\"}}\n{{\"zzz\":\"cut off");
        let inspection = inspect_jsonl_sample(source.as_bytes(), true);
        assert_eq!(inspection.records, 1);
        assert_eq!(inspection.suggested.body, ["zzz"]);
        assert!(inspection.suggested.title.is_none());
        assert!(inspect_jsonl_sample(b"{\"a\":", true).keys.is_empty());
    }
}
