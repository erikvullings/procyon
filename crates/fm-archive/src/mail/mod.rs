//! E-mail files (task 0520): MIME messages (`.eml`) and Outlook items (`.msg`), read into one
//! model that both the preview and the `archive://` view of a message's attachments use, so the
//! names shown in one are the names found in the other.
//!
//! Everything works on a bounded in-memory file. Part count and nesting depth are capped, an
//! attached message stays an attachment (it is never expanded), and attachment names are reduced
//! to a plain file name.

mod mime;
mod msg;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use chrono::{DateTime, Utc};

/// Largest mail file read.
pub const MAX_MAIL_BYTES: u64 = 64 * 1024 * 1024;
/// Most MIME parts or `.msg` attachments read.
const MAX_PARTS: usize = 1000;
/// Longest attachment name kept, in bytes.
const MAX_NAME_BYTES: usize = 200;
/// Compound file signature of a `.msg`.
pub(crate) const MSG_MAGIC: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";

/// One file carried by a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailAttachment {
    /// A plain, unique file name: no directories, no characters `archive://` reserves.
    pub name: String,
    /// The declared media type, lower case.
    pub content_type: String,
    /// The id the HTML body refers to with `cid:`, without angle brackets.
    pub content_id: Option<String>,
    /// The decoded bytes.
    pub data: Vec<u8>,
}

/// What a message holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailMessage {
    /// Subject line.
    pub subject: Option<String>,
    /// Sender.
    pub from: Option<String>,
    /// Recipients.
    pub to: Option<String>,
    /// Copied recipients.
    pub cc: Option<String>,
    /// When it was sent.
    pub date: Option<DateTime<Utc>>,
    /// Plain-text body.
    pub text: Option<String>,
    /// HTML body, untrusted: sanitise before showing.
    pub html: Option<String>,
    /// Attached files, in message order.
    pub attachments: Vec<MailAttachment>,
    /// Whether parts beyond the limits were left out.
    pub truncated: bool,
}

/// Why a file could not be read as mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MailError {
    /// The file is larger than [`MAX_MAIL_BYTES`].
    #[error("the message is too large to read")]
    TooLarge,
    /// Neither a MIME message nor an Outlook item.
    #[error("this file is not a readable e-mail message")]
    NotMail,
}

/// Reads a `.eml` or `.msg` file; which of the two is told by its first bytes.
///
/// # Errors
///
/// The file is too large or is not a message.
pub fn read_mail(bytes: &[u8]) -> Result<MailMessage, MailError> {
    if bytes.len() as u64 > MAX_MAIL_BYTES {
        return Err(MailError::TooLarge);
    }
    let mut message = if bytes.starts_with(MSG_MAGIC) {
        msg::read(bytes)?
    } else {
        mime::read(bytes)?
    };
    let mut taken = HashSet::new();
    for attachment in &mut message.attachments {
        attachment.name = unique_name(&safe_name(&attachment.name), &mut taken);
    }
    Ok(message)
}

/// A plain file name out of whatever a sender wrote.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let cleaned: String = base
        .chars()
        .map(|character| match character {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' | '#' | '!' | '%' => '_',
            // Direction overrides would disguise an extension.
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' => '_',
            other if other.is_control() => '_',
            other => other,
        })
        .collect();
    let trimmed = cleaned.trim_matches(|character: char| character == '.' || character == ' ');
    if trimmed.is_empty() {
        return "attachment".to_owned();
    }
    let shortened = shorten(trimmed);
    let stem = shortened.split('.').next().unwrap_or_default();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
        || (stem.len() == 4
            && (stem[..3].eq_ignore_ascii_case("COM") || stem[..3].eq_ignore_ascii_case("LPT"))
            && stem.ends_with(|last: char| last.is_ascii_digit()));
    if device {
        format!("_{shortened}")
    } else {
        shortened
    }
}

/// Cuts a long name, keeping its extension.
fn shorten(name: &str) -> String {
    if name.len() <= MAX_NAME_BYTES {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    let extension = if extension.len() <= 20 { extension } else { "" };
    let mut end = MAX_NAME_BYTES - extension.len();
    while !stem.is_char_boundary(end.min(stem.len())) {
        end -= 1;
    }
    format!("{}{extension}", &stem[..end.min(stem.len())])
}

/// `("report", ".pdf")`; the extension is empty when there is none.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// Numbers a repeated name, comparing without case as the file systems of two hosts do.
fn unique_name(name: &str, taken: &mut HashSet<String>) -> String {
    let (stem, extension) = split_extension(name);
    let mut candidate = name.to_owned();
    let mut number = 1;
    while !taken.insert(candidate.to_lowercase()) {
        number += 1;
        candidate = format!("{stem} ({number}){extension}");
    }
    candidate
}
