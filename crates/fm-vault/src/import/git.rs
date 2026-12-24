//! `~/.git-credentials`: one `scheme://user:password@host` URL per line.

use percent_encoding::percent_decode_str;

use super::{ImportFile, ImportFormat, ImportRejection};
use crate::{Item, VaultError};

/// `None` when the first line is not such a URL.
pub(super) fn parse(text: &str) -> Result<Option<ImportFile>, VaultError> {
    let mut lines = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .peekable();
    if !lines
        .peek()
        .is_some_and(|(_, line)| url::Url::parse(line.trim()).is_ok_and(|url| url.has_host()))
    {
        return Ok(None);
    }
    let mut file = ImportFile::new(ImportFormat::GitCredentials);
    for (index, line) in lines {
        file.add(index + 1, credential(line))?;
    }
    Ok(Some(file))
}

fn credential(line: &str) -> Result<Item, ImportRejection> {
    let url = url::Url::parse(line.trim()).map_err(|_| ImportRejection::Unreadable)?;
    let host = url.host_str().ok_or(ImportRejection::Unreadable)?;
    let host = url
        .port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"));
    let decode = |text: &str| percent_decode_str(text).decode_utf8_lossy().into_owned();
    let username = decode(url.username());
    let password = decode(url.password().ok_or(ImportRejection::NoSecret)?);
    if password.is_empty() {
        return Err(ImportRejection::NoSecret);
    }
    Ok(Item::imported(
        "computer",
        &host,
        &[
            ("host", &host),
            ("username", &username),
            ("password", &password),
            ("protocol", url.scheme()),
        ],
        "",
        None,
    ))
}
