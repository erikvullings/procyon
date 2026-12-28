//! A bounded walk over a MIME message. `mail-parser` reads each header block; the parts are
//! split here, because its whole-message parser recurses once per nested message and a hostile
//! file can exhaust the stack.

use base64::Engine as _;
use chrono::{DateTime, Utc};
use mail_parser::{Address, Message, MessageParser, MessagePart, MimeHeaders};

use super::{MAX_PARTS, MailAttachment, MailError, MailMessage};

/// Deepest multipart nesting followed; deeper parts are kept as attachments.
const MAX_DEPTH: usize = 32;
/// Longest header block of one part.
const MAX_HEADER_BYTES: usize = 256 * 1024;

pub(super) fn read(bytes: &[u8]) -> Result<MailMessage, MailError> {
    let (head, body) = split_headers(bytes);
    let headers = parse_headers(head).ok_or(MailError::NotMail)?;
    if headers.subject().is_none()
        && headers.from().is_none()
        && headers.to().is_none()
        && headers.date().is_none()
        && headers.content_type().is_none()
        && headers.header("MIME-Version").is_none()
    {
        return Err(MailError::NotMail);
    }
    let mut message = MailMessage {
        subject: headers.subject().map(str::to_owned),
        from: headers.from().map(addresses),
        to: headers.to().map(addresses),
        cc: headers.cc().map(addresses),
        date: date(&headers),
        ..MailMessage::default()
    };
    let mut parts = 0;
    walk(
        headers.parts.first(),
        body,
        "text/plain",
        0,
        &mut parts,
        &mut message,
    );
    Ok(message)
}

/// The sending time of a parsed header block.
pub(super) fn date(headers: &Message<'_>) -> Option<DateTime<Utc>> {
    headers
        .date()
        .filter(|date| date.is_valid())
        .and_then(|date| DateTime::from_timestamp(date.to_timestamp(), 0))
}

/// `Name <address>, address`.
pub(super) fn addresses(list: &Address<'_>) -> String {
    list.iter()
        .take(MAX_PARTS)
        .map(|entry| match (entry.name(), entry.address()) {
            (Some(name), Some(address)) => format!("{name} <{address}>"),
            (Some(only), None) | (None, Some(only)) => only.to_owned(),
            (None, None) => String::new(),
        })
        .filter(|entry| !entry.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The headers of one part, without its body (which is what keeps this from recursing).
pub(super) fn parse_headers(head: &[u8]) -> Option<Message<'_>> {
    if head.len() > MAX_HEADER_BYTES {
        return None;
    }
    // Every header accessor of `mail-parser` expects a first part to exist.
    MessageParser::default()
        .parse_headers(head)
        .filter(|headers| !headers.parts.is_empty())
}

/// Splits at the first empty line; the header block keeps it.
fn split_headers(part: &[u8]) -> (&[u8], &[u8]) {
    let mut start = 0;
    for line in part.split_inclusive(|byte| *byte == b'\n') {
        let end = start + line.len();
        if line == b"\n" || line == b"\r\n" {
            return part.split_at(end);
        }
        start = end;
    }
    (part, &[])
}

/// The parts between the `--boundary` lines of a multipart body.
fn split_parts<'a>(body: &'a [u8], boundary: &str, limit: usize) -> Vec<&'a [u8]> {
    let delimiter = format!("--{boundary}").into_bytes();
    let mut found = Vec::new();
    let mut part_start = None;
    let mut offset = 0;
    for line in body.split_inclusive(|byte| *byte == b'\n') {
        let text = line.trim_ascii_end();
        let rest = text.strip_prefix(delimiter.as_slice());
        if matches!(rest, Some(b"" | b"--")) {
            if let Some(start) = part_start.take() {
                // The line break before a boundary belongs to the boundary.
                let part = &body[start..offset];
                let part = part.strip_suffix(b"\n").unwrap_or(part);
                found.push(part.strip_suffix(b"\r").unwrap_or(part));
            }
            if rest == Some(b"--") || found.len() >= limit {
                return found;
            }
            part_start = Some(offset + line.len());
        }
        offset += line.len();
    }
    // A cut-off message still shows its last part.
    if let Some(start) = part_start {
        found.push(&body[start.min(body.len())..]);
    }
    found
}

fn decode_transfer(headers: Option<&MessagePart<'_>>, body: &[u8]) -> Vec<u8> {
    let encoding = headers
        .and_then(MimeHeaders::content_transfer_encoding)
        .unwrap_or_default()
        .to_ascii_lowercase();
    match encoding.as_str() {
        "base64" => {
            let compact: Vec<u8> = body
                .iter()
                .copied()
                .filter(|byte| !byte.is_ascii_whitespace())
                .collect();
            base64::engine::general_purpose::STANDARD
                .decode(&compact)
                .ok()
                .or_else(|| mail_parser::decoders::base64::base64_decode(&compact))
                .unwrap_or_else(|| body.to_vec())
        }
        "quoted-printable" => {
            mail_parser::decoders::quoted_printable::quoted_printable_decode(body)
                .unwrap_or_else(|| body.to_vec())
        }
        _ => body.to_vec(),
    }
}

fn decode_charset(charset: Option<&str>, bytes: &[u8]) -> String {
    let encoding = charset
        .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    encoding.decode(bytes).0.into_owned()
}

fn walk(
    headers: Option<&MessagePart<'_>>,
    body: &[u8],
    default_type: &str,
    depth: usize,
    parts: &mut usize,
    message: &mut MailMessage,
) {
    let declared = headers.and_then(MimeHeaders::content_type);
    let content_type = declared.map_or_else(
        || default_type.to_owned(),
        |kind| match kind.subtype() {
            Some(subtype) => format!("{}/{subtype}", kind.ctype()).to_ascii_lowercase(),
            None => kind.ctype().to_ascii_lowercase(),
        },
    );
    if content_type.starts_with("multipart/")
        && depth < MAX_DEPTH
        && let Some(boundary) = declared.and_then(|kind| kind.attribute("boundary"))
    {
        let inner_default = if content_type == "multipart/digest" {
            "message/rfc822"
        } else {
            "text/plain"
        };
        for part in split_parts(body, boundary, MAX_PARTS + 1) {
            if *parts >= MAX_PARTS {
                message.truncated = true;
                return;
            }
            *parts += 1;
            let (head, rest) = split_headers(part);
            let headers = parse_headers(head);
            walk(
                headers.as_ref().and_then(|headers| headers.parts.first()),
                rest,
                inner_default,
                depth + 1,
                parts,
                message,
            );
        }
        return;
    }

    let disposition = headers.and_then(MimeHeaders::content_disposition);
    let attached =
        disposition.is_some_and(|value| value.ctype().eq_ignore_ascii_case("attachment"));
    let name = disposition
        .and_then(|value| value.attribute("filename"))
        .or_else(|| declared.and_then(|value| value.attribute("name")));
    let data = decode_transfer(headers, body);
    let is_body = !attached && name.is_none();
    let charset = declared.and_then(|value| value.attribute("charset"));
    if is_body && content_type == "text/plain" && message.text.is_none() {
        message.text = Some(decode_charset(charset, &data));
        return;
    }
    if is_body && content_type == "text/html" && message.html.is_none() {
        message.html = Some(decode_charset(charset, &data));
        return;
    }
    let name = match name {
        Some(name) => name.to_owned(),
        None if content_type == "message/rfc822" => {
            let subject = parse_headers(split_headers(&data).0)
                .and_then(|inner| inner.subject().map(str::to_owned));
            format!("{}.eml", subject.unwrap_or_else(|| "message".to_owned()))
        }
        None => match content_type.split_once('/') {
            Some(("image", kind)) => format!("image.{kind}"),
            Some(("text", "calendar")) => "invite.ics".to_owned(),
            Some(("text", "plain")) => "text.txt".to_owned(),
            Some(("text", "html")) => "page.html".to_owned(),
            _ => "attachment".to_owned(),
        },
    };
    message.attachments.push(MailAttachment {
        name,
        content_type,
        content_id: headers
            .and_then(MimeHeaders::content_id)
            .map(|id| id.trim_matches(['<', '>']).to_owned()),
        data,
    });
}
