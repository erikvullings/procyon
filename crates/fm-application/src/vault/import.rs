//! Importing another program's export (task 0558). The file is read again for the import itself,
//! and refused when it is no longer what was previewed.

use std::io::Read as _;
use std::path::Path;

use fm_transport_dto::{
    VaultImportEntryDto, VaultImportFormatDto, VaultImportPreviewDto, VaultImportRejectedDto,
    VaultImportRejectionDto, VaultImportRequestDto, VaultImportResultDto, VaultImportStatusDto,
};
use fm_vault::{ImportFile, ImportFormat, ImportRejection, ImportStatus, parse_import};
use zeroize::Zeroizing;

use super::{VaultService, absolute, rejected, vault_error};
use crate::ApplicationError;
use crate::rejection::reason;

/// An export is text about one person's accounts.
const MAX_IMPORT_BYTES: u64 = 8 * 1024 * 1024;

fn unreadable() -> ApplicationError {
    rejected(
        reason::VAULT_IMPORT_FILE_FAILED,
        "the export could not be read as a text file of at most 8 MB",
    )
}

/// The file's entries and a digest of its content.
fn read(path: &Path) -> Result<(ImportFile, String), ApplicationError> {
    // Not opened unless it is a plain file: a pipe would block.
    if !std::fs::metadata(path).is_ok_and(|found| found.is_file()) {
        return Err(unreadable());
    }
    let file = std::fs::File::open(path).map_err(|_| unreadable())?;
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(MAX_IMPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(unreadable());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| unreadable())?;
    let parsed = parse_import(text).map_err(vault_error)?;
    Ok((parsed, blake3::hash(&bytes).to_hex().to_string()))
}

fn format_dto(format: ImportFormat) -> VaultImportFormatDto {
    match format {
        ImportFormat::Csv => VaultImportFormatDto::Csv,
        ImportFormat::GitCredentials => VaultImportFormatDto::GitCredentials,
        ImportFormat::Otpauth => VaultImportFormatDto::Otpauth,
        ImportFormat::Aegis => VaultImportFormatDto::Aegis,
        ImportFormat::TwoFas => VaultImportFormatDto::TwoFas,
        ImportFormat::GoogleAuthenticator => VaultImportFormatDto::GoogleAuthenticator,
    }
}

fn status_dto(status: ImportStatus) -> VaultImportStatusDto {
    match status {
        ImportStatus::New => VaultImportStatusDto::New,
        ImportStatus::Duplicate => VaultImportStatusDto::Duplicate,
        ImportStatus::Differs => VaultImportStatusDto::Differs,
    }
}

fn rejection_dto(rejection: ImportRejection) -> VaultImportRejectionDto {
    match rejection {
        ImportRejection::NoSecret => VaultImportRejectionDto::NoSecret,
        ImportRejection::BadAuthenticator => VaultImportRejectionDto::BadAuthenticator,
        ImportRejection::Unsupported => VaultImportRejectionDto::Unsupported,
        ImportRejection::Unreadable => VaultImportRejectionDto::Unreadable,
    }
}

impl VaultService {
    /// What importing a file would do. Changes nothing.
    pub(crate) async fn preview_import(
        &self,
        request: VaultImportRequestDto,
    ) -> Result<VaultImportPreviewDto, ApplicationError> {
        let path = absolute(&request.path)?;
        self.with_vault(true, move |vault| {
            let (file, digest) = read(&path)?;
            let status = vault.import_status(&file.items);
            Ok(VaultImportPreviewDto {
                format: format_dto(file.format),
                entries: file
                    .items
                    .iter()
                    .zip(status)
                    .map(|(item, status)| VaultImportEntryDto {
                        title: item.title.clone(),
                        kind: item.kind.clone(),
                        status: status_dto(status),
                    })
                    .collect(),
                rejected: file
                    .rejected
                    .iter()
                    .map(|entry| VaultImportRejectedDto {
                        row: u32::try_from(entry.row).unwrap_or(u32::MAX),
                        reason: rejection_dto(entry.reason),
                    })
                    .collect(),
                digest,
            })
        })
        .await
    }

    /// Adds the previewed file's new entries in one save.
    pub(crate) async fn import(
        &self,
        request: VaultImportRequestDto,
    ) -> Result<VaultImportResultDto, ApplicationError> {
        let path = absolute(&request.path)?;
        self.with_vault(true, move |vault| {
            let (file, digest) = read(&path)?;
            if request.digest.as_deref() != Some(digest.as_str()) {
                return Err(rejected(
                    reason::VAULT_IMPORT_CHANGED,
                    "the file changed since the preview",
                ));
            }
            let added = vault.import(file.items).map_err(vault_error)?;
            Ok(VaultImportResultDto {
                added: u32::try_from(added).unwrap_or(u32::MAX),
            })
        })
        .await
    }
}
