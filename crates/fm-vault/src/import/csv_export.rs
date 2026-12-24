//! Password CSV files. Chrome writes `name,url,username,password,note`, Firefox starts with
//! `url,username,password`, Apple's Passwords app has `Title,URL,Username,Password,Notes,OTPAuth`.

use super::{ImportFile, ImportFormat, ImportRejection};
use crate::{Item, Totp, VaultError};

pub(super) fn parse(text: &str) -> Result<ImportFile, VaultError> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = reader
        .headers()
        .map_err(|_| VaultError::UnknownImport)?
        .iter()
        .map(|header| header.trim().to_lowercase())
        .collect();
    let column = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| headers.iter().position(|header| header == name))
    };
    let (Some(url), Some(username), Some(password)) = (
        column(&["url"]),
        column(&["username"]),
        column(&["password"]),
    ) else {
        return Err(VaultError::UnknownImport);
    };
    let title = column(&["name", "title"]);
    let notes = column(&["note", "notes"]);
    let otpauth = column(&["otpauth"]);

    let mut file = ImportFile::new(ImportFormat::Csv);
    let mut previous_line = 1;
    for record in reader.records() {
        let Ok(record) = record else {
            file.add(previous_line + 1, Err(ImportRejection::Unreadable))?;
            continue;
        };
        let row = record.position().map_or(previous_line + 1, |position| {
            usize::try_from(position.line()).unwrap_or(usize::MAX)
        });
        previous_line = row;
        let value = |index: Option<usize>| {
            index
                .and_then(|index| record.get(index))
                .unwrap_or_default()
        };
        file.add(
            row,
            entry(
                value(title),
                value(Some(url)),
                value(Some(username)),
                value(Some(password)),
                value(notes),
                value(otpauth),
            ),
        )?;
    }
    Ok(file)
}

fn entry(
    title: &str,
    url: &str,
    username: &str,
    password: &str,
    notes: &str,
    otpauth: &str,
) -> Result<Item, ImportRejection> {
    // Firefox lists its own sync token among the logins.
    if url.starts_with("chrome://") {
        return Err(ImportRejection::Unsupported);
    }
    let totp = match otpauth.trim() {
        "" => None,
        link => Some(Totp::parse(link).map_err(|_| ImportRejection::BadAuthenticator)?),
    };
    if password.is_empty() && totp.is_none() {
        return Err(ImportRejection::NoSecret);
    }
    let host = url::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned));
    let title = [
        title.trim(),
        host.as_deref().unwrap_or_default(),
        url,
        username,
    ]
    .into_iter()
    .find(|candidate| !candidate.is_empty())
    .unwrap_or("?");
    Ok(Item::imported(
        "website",
        title,
        &[
            ("urls", url),
            ("username", username),
            ("password", password),
        ],
        notes,
        totp,
    ))
}
