//! Which items a collection already has.

use std::collections::HashSet;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::address::canonical_url;
use crate::record::{RecordType, ResearchRecord};

/// What is read of a line that may come from any program: enough to recognise and file it.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Head {
    #[serde(default)]
    format: serde_json::Value,
    #[serde(default)]
    id: serde_json::Value,
    #[serde(rename = "type", default)]
    kind: serde_json::Value,
    #[serde(default)]
    url: serde_json::Value,
    #[serde(default)]
    text: serde_json::Value,
    #[serde(default)]
    channel: serde_json::Value,
}

impl Head {
    /// The head of a line, when it is a JSON object.
    pub(crate) fn parse(line: &[u8]) -> Option<Self> {
        // An array would deserialize into the struct field by field.
        if line.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
            return None;
        }
        serde_json::from_slice(line).ok()
    }

    /// The type, when it is one of ours.
    pub(crate) fn kind(&self) -> Option<RecordType> {
        RecordType::parse(self.kind.as_str()?)
    }

    /// The channel's id and title.
    pub(crate) fn channel(&self) -> (Option<&str>, Option<&str>) {
        (
            self.channel.get("name").and_then(|name| name.as_str()),
            self.channel.get("title").and_then(|title| title.as_str()),
        )
    }

    /// Whether the record states its format; its id then is one of ours.
    fn is_ours(&self) -> bool {
        self.format
            .as_str()
            .is_some_and(|format| format.starts_with("research/"))
    }
}

/// The items of a collection, as digests: 16 bytes per item.
#[derive(Debug, Default)]
pub(crate) struct KnownItems(HashSet<[u8; 16]>);

impl KnownItems {
    /// Remembers an item read from a file.
    pub(crate) fn add_line(&mut self, head: &Head) {
        if let Some(id) = head.id.as_str() {
            self.0.insert(digest(&["id", id]));
        }
        // Another program's ids mean nothing here, so its items are recognised by what they are.
        if !head.is_ours()
            && let (Some(kind), Some(url)) = (head.kind(), head.url.as_str())
        {
            self.0
                .insert(item_digest(kind, url, head.text.as_str().unwrap_or("")));
        }
    }

    /// Remembers a record that was written.
    pub(crate) fn add(&mut self, record: &ResearchRecord) {
        self.0.insert(digest(&["id", &record.id]));
    }

    /// Whether the collection has this item.
    pub(crate) fn contains(&self, record: &ResearchRecord) -> bool {
        self.0.contains(&digest(&["id", &record.id]))
            || self
                .0
                .contains(&item_digest(record.kind, &record.url, &record.text))
    }
}

/// An item by its type and address. Comments share their video's address, so their text counts too.
fn item_digest(kind: RecordType, url: &str, text: &str) -> [u8; 16] {
    let text = if kind == RecordType::YoutubeComment {
        text.trim()
    } else {
        ""
    };
    digest(&["item", kind.as_str(), &canonical_url(url), text])
}

pub(crate) fn digest(parts: &[&str]) -> [u8; 16] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    let mut short = [0; 16];
    short.copy_from_slice(&hasher.finalize()[..16]);
    short
}
