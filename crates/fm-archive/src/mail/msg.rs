//! Outlook `.msg` items: MAPI properties stored as streams of a compound file ([MS-OXMSG]).

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use super::{MAX_PARTS, MailAttachment, MailError, MailMessage, mime};

const ATTACHMENT_PREFIX: &str = "__attach_version1.0_#";
/// Size of the header of the top-level property stream.
const MESSAGE_PROPERTIES_HEADER: usize = 32;
/// Seconds between 1601-01-01 and the Unix epoch.
const FILETIME_EPOCH_SECONDS: i64 = 11_644_473_600;

type Compound<'a> = cfb::CompoundFile<Cursor<&'a [u8]>>;

/// Reads streams while keeping their total within the size of the file: streams can share
/// sectors, and a small hostile file must not expand into gigabytes.
struct Reader<'a> {
    file: Compound<'a>,
    budget: u64,
}

impl Reader<'_> {
    fn stream(&mut self, path: &Path) -> Option<Vec<u8>> {
        if !self.file.is_stream(path) {
            return None;
        }
        let stream = self.file.open_stream(path).ok()?;
        if stream.len() > self.budget {
            return None;
        }
        let mut bytes = Vec::new();
        stream.take(self.budget).read_to_end(&mut bytes).ok()?;
        self.budget -= bytes.len() as u64;
        Some(bytes)
    }

    /// A string property: UTF-16 (`001F`) or the ANSI form (`001E`).
    fn text(&mut self, storage: &Path, property: &str) -> Option<String> {
        let unicode = storage.join(format!("__substg1.0_{property}001F"));
        let text = match self.stream(&unicode) {
            Some(bytes) => encoding_rs::UTF_16LE.decode(&bytes).0.into_owned(),
            None => {
                let bytes = self.stream(&storage.join(format!("__substg1.0_{property}001E")))?;
                encoding_rs::WINDOWS_1252.decode(&bytes).0.into_owned()
            }
        };
        let text = text.trim_end_matches('\0');
        (!text.is_empty()).then(|| text.to_owned())
    }

    fn binary(&mut self, storage: &Path, property: &str) -> Option<Vec<u8>> {
        self.stream(&storage.join(format!("__substg1.0_{property}0102")))
    }
}

/// A `PT_SYSTIME` value of the message's fixed-size properties.
fn time(properties: &[u8], tag: u32) -> Option<DateTime<Utc>> {
    let entry = properties
        .get(MESSAGE_PROPERTIES_HEADER..)?
        .as_chunks::<16>()
        .0
        .iter()
        .find(|entry| entry[..4] == tag.to_le_bytes())?;
    let ticks = u64::from_le_bytes(entry[8..16].try_into().ok()?);
    let seconds = i64::try_from(ticks / 10_000_000).ok()?;
    DateTime::from_timestamp(seconds.checked_sub(FILETIME_EPOCH_SECONDS)?, 0)
}

fn sender(reader: &mut Reader<'_>, root: &Path) -> Option<String> {
    let name = reader.text(root, "0C1A");
    let address = reader
        .text(root, "5D01")
        .or_else(|| reader.text(root, "0C1F"))
        .filter(|address| address.contains('@'));
    match (name, address) {
        (Some(name), Some(address)) if name != address => Some(format!("{name} <{address}>")),
        (name, address) => name.or(address),
    }
}

pub(super) fn read(bytes: &[u8]) -> Result<MailMessage, MailError> {
    let file = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|_| MailError::NotMail)?;
    let mut reader = Reader {
        file,
        budget: bytes.len() as u64,
    };
    let root = PathBuf::from("/");
    let properties = reader.stream(&root.join("__properties_version1.0"));
    let mut message = MailMessage {
        subject: reader.text(&root, "0037"),
        from: sender(&mut reader, &root),
        to: reader.text(&root, "0E04"),
        cc: reader.text(&root, "0E03"),
        date: properties.as_deref().and_then(|properties| {
            time(properties, 0x0039_0040).or_else(|| time(properties, 0x0E06_0040))
        }),
        text: reader.text(&root, "1000"),
        ..MailMessage::default()
    };
    // Every Outlook item has the property stream; a `.doc` renamed to `.msg` does not.
    if properties.is_none() && message.subject.is_none() && message.text.is_none() {
        return Err(MailError::NotMail);
    }
    message.html = match reader.binary(&root, "1013") {
        Some(html) => Some(match String::from_utf8(html) {
            Ok(text) => text,
            Err(error) => encoding_rs::WINDOWS_1252
                .decode(error.as_bytes())
                .0
                .into_owned(),
        }),
        None => reader.text(&root, "1013"),
    };
    if let Some(headers) = reader.text(&root, "007D")
        && let Some(headers) = mime::parse_headers(headers.as_bytes())
    {
        message.date = message.date.or_else(|| mime::date(&headers));
        message.from = message.from.or_else(|| headers.from().map(mime::addresses));
    }

    let mut storages: Vec<PathBuf> = reader
        .file
        .read_root_storage()
        .filter(|entry| entry.is_storage() && entry.name().starts_with(ATTACHMENT_PREFIX))
        .take(MAX_PARTS + 1)
        .map(|entry| entry.path().to_path_buf())
        .collect();
    storages.sort();
    if storages.len() > MAX_PARTS {
        storages.truncate(MAX_PARTS);
        message.truncated = true;
    }
    for storage in storages {
        // An attached Outlook item is a storage, not a byte stream; it is left out.
        let Some(data) = reader.binary(&storage, "3701") else {
            message.truncated = true;
            continue;
        };
        let name = reader
            .text(&storage, "3707")
            .or_else(|| reader.text(&storage, "3704"))
            .or_else(|| reader.text(&storage, "3001"))
            .unwrap_or_default();
        message.attachments.push(MailAttachment {
            name,
            content_type: reader
                .text(&storage, "370E")
                .unwrap_or_else(|| "application/octet-stream".to_owned())
                .to_ascii_lowercase(),
            content_id: reader.text(&storage, "3712"),
            data,
        });
    }
    Ok(message)
}
