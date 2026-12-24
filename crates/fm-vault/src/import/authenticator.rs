//! Exports of authenticator apps.

use base64::Engine as _;
use prost::Message as _;
use serde::Deserialize;
use zeroize::Zeroizing;

use super::{ImportFile, ImportFormat, ImportRejection};
use crate::{Item, Totp, VaultError};

fn code_item(totp: Totp, name: &str, notes: &str) -> Item {
    let title = [totp.issuer.as_str(), name, totp.account.as_str()]
        .into_iter()
        .find(|candidate| !candidate.trim().is_empty())
        .unwrap_or("?")
        .to_owned();
    Item::imported("totp", &title, &[], notes, Some(totp))
}

/// `otpauth://` and `otpauth-migration://` links, one per line.
pub(super) fn links(text: &str) -> Result<ImportFile, VaultError> {
    let mut file = ImportFile::new(if text.contains("otpauth-migration://") {
        ImportFormat::GoogleAuthenticator
    } else {
        ImportFormat::Otpauth
    });
    for (index, line) in text.lines().enumerate() {
        let (row, line) = (index + 1, line.trim());
        if line.is_empty() {
            continue;
        }
        if line.starts_with("otpauth-migration://") {
            for (position, entry) in migration(line)?.into_iter().enumerate() {
                file.add(position + 1, entry)?;
            }
        } else if line.starts_with("otpauth://hotp/") {
            file.add(row, Err(ImportRejection::Unsupported))?;
        } else {
            let entry = Totp::parse(line)
                .ok()
                .filter(|_| line.starts_with("otpauth://"))
                .map(|totp| code_item(totp, "", ""))
                .ok_or(ImportRejection::BadAuthenticator);
            file.add(row, entry)?;
        }
    }
    Ok(file)
}

/// Google Authenticator's export message, as reverse engineered (see dim13/otpauth).
#[derive(Clone, PartialEq, prost::Message)]
struct Migration {
    #[prost(message, repeated, tag = "1")]
    otp_parameters: Vec<OtpParameters>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct OtpParameters {
    #[prost(bytes = "vec", tag = "1")]
    secret: Vec<u8>,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(string, tag = "3")]
    issuer: String,
    #[prost(int32, tag = "4")]
    algorithm: i32,
    #[prost(int32, tag = "5")]
    digits: i32,
    #[prost(int32, tag = "6")]
    kind: i32,
}

fn migration(link: &str) -> Result<Vec<Result<Item, ImportRejection>>, VaultError> {
    let url = url::Url::parse(link).map_err(|_| VaultError::UnknownImport)?;
    let data = url
        .query_pairs()
        .find(|(name, _)| name == "data")
        // A `+` that was not percent escaped arrives as a space.
        .map(|(_, value)| Zeroizing::new(value.replace(' ', "+")))
        .ok_or(VaultError::UnknownImport)?;
    let bytes = Zeroizing::new(
        base64::engine::general_purpose::STANDARD
            .decode(data.as_bytes())
            .map_err(|_| VaultError::UnknownImport)?,
    );
    let payload = Migration::decode(bytes.as_slice()).map_err(|_| VaultError::UnknownImport)?;
    Ok(payload.otp_parameters.into_iter().map(migrated).collect())
}

fn migrated(parameters: OtpParameters) -> Result<Item, ImportRejection> {
    let secret = Zeroizing::new(parameters.secret);
    // 2 is TOTP; 1 counts instead of using the time.
    if parameters.kind != 2 {
        return Err(ImportRejection::Unsupported);
    }
    let algorithm = match parameters.algorithm {
        0 | 1 => "SHA1",
        2 => "SHA256",
        3 => "SHA512",
        _ => return Err(ImportRejection::Unsupported),
    };
    let digits = if parameters.digits == 2 { 8 } else { 6 };
    let (issuer, account) = match parameters.name.split_once(':') {
        Some((issuer, account)) if parameters.issuer.is_empty() => (issuer, account),
        Some((issuer, account)) if issuer == parameters.issuer => (issuer, account),
        _ => (parameters.issuer.as_str(), parameters.name.as_str()),
    };
    Totp::imported(
        &base32(&secret),
        issuer,
        account,
        Some(algorithm),
        Some(digits),
        None,
    )
    .map(|totp| code_item(totp, &parameters.name, ""))
    .map_err(|_| ImportRejection::BadAuthenticator)
}

fn base32(bytes: &[u8]) -> Zeroizing<String> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut text = Zeroizing::new(String::with_capacity(bytes.len().div_ceil(5) * 8));
    let (mut buffer, mut bits) = (0u32, 0u32);
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            text.push(char::from(ALPHABET[(buffer >> bits) as usize & 31]));
        }
    }
    if bits > 0 {
        text.push(char::from(ALPHABET[(buffer << (5 - bits)) as usize & 31]));
    }
    text
}

#[derive(Deserialize)]
struct Aegis {
    db: serde_json::Value,
}

#[derive(Deserialize)]
struct AegisDb {
    entries: Vec<AegisEntry>,
}

#[derive(Deserialize)]
struct AegisEntry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    issuer: Option<String>,
    #[serde(default)]
    note: Option<String>,
    info: AegisInfo,
}

#[derive(Deserialize)]
struct AegisInfo {
    secret: String,
    algo: Option<String>,
    digits: Option<u32>,
    period: Option<u32>,
}

/// 2FAS's backup model (`BackupContent` and `BackupService` in twofas/2fas-android).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TwoFas {
    #[serde(default)]
    services: Vec<TwoFasService>,
    services_encrypted: Option<String>,
    reference: Option<String>,
}

#[derive(Deserialize)]
struct TwoFasService {
    #[serde(default)]
    name: String,
    #[serde(default)]
    secret: String,
    #[serde(default)]
    otp: TwoFasOtp,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct TwoFasOtp {
    account: Option<String>,
    issuer: Option<String>,
    digits: Option<u32>,
    period: Option<u32>,
    algorithm: Option<String>,
    token_type: Option<String>,
}

pub(super) fn json(text: &str) -> Result<ImportFile, VaultError> {
    // The parser's messages would quote the file, so they are dropped.
    let unknown = |_| VaultError::UnknownImport;
    let value: serde_json::Value = serde_json::from_str(text).map_err(unknown)?;
    if value.get("db").is_some() {
        aegis(serde_json::from_value(value).map_err(unknown)?)
    } else if value.get("schemaVersion").is_some() {
        two_fas(serde_json::from_value(value).map_err(unknown)?)
    } else {
        Err(VaultError::UnknownImport)
    }
}

fn aegis(export: Aegis) -> Result<ImportFile, VaultError> {
    if export.db.is_string() {
        return Err(VaultError::EncryptedImport);
    }
    let db: AegisDb = serde_json::from_value(export.db).map_err(|_| VaultError::UnknownImport)?;
    let mut file = ImportFile::new(ImportFormat::Aegis);
    for (index, entry) in db.entries.into_iter().enumerate() {
        let secret = Zeroizing::new(entry.info.secret);
        let item = if entry.kind == "totp" {
            let name = entry.name.unwrap_or_default();
            Totp::imported(
                &secret,
                &entry.issuer.unwrap_or_default(),
                &name,
                entry.info.algo.as_deref(),
                entry.info.digits,
                entry.info.period,
            )
            .map(|totp| code_item(totp, &name, &entry.note.unwrap_or_default()))
            .map_err(|_| ImportRejection::BadAuthenticator)
        } else {
            Err(ImportRejection::Unsupported)
        };
        file.add(index + 1, item)?;
    }
    Ok(file)
}

fn two_fas(export: TwoFas) -> Result<ImportFile, VaultError> {
    let filled = |text: &Option<String>| text.as_deref().is_some_and(|text| !text.is_empty());
    if filled(&export.services_encrypted) || filled(&export.reference) {
        return Err(VaultError::EncryptedImport);
    }
    let mut file = ImportFile::new(ImportFormat::TwoFas);
    for (index, service) in export.services.into_iter().enumerate() {
        let secret = Zeroizing::new(service.secret);
        let otp = service.otp;
        let item = if otp
            .token_type
            .as_deref()
            .is_none_or(|kind| kind.eq_ignore_ascii_case("totp"))
        {
            Totp::imported(
                &secret,
                otp.issuer.as_deref().unwrap_or(&service.name),
                otp.account.as_deref().unwrap_or_default(),
                otp.algorithm.as_deref(),
                otp.digits,
                otp.period,
            )
            .map(|totp| code_item(totp, &service.name, ""))
            .map_err(|_| ImportRejection::BadAuthenticator)
        } else {
            Err(ImportRejection::Unsupported)
        };
        file.add(index + 1, item)?;
    }
    Ok(file)
}
