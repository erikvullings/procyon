//! Importing another program's export (task 0558). The host sends the text of the file the person
//! picked; nothing is read from disk here.

use fm_transport_dto::{
    VaultImportEntryDto, VaultImportFormatDto, VaultImportPreviewDto, VaultImportRejectedDto,
    VaultImportRejectionDto, VaultImportRequestDto, VaultImportResultDto, VaultImportStatusDto,
};
use fm_vault::{ImportFile, ImportFormat, ImportRejection, ImportStatus, parse_import};
use zeroize::Zeroizing;

use super::{VaultService, rejected, vault_error};
use crate::ApplicationError;
use crate::rejection::reason;

/// An export is text about one person's accounts.
const MAX_IMPORT_BYTES: usize = 8 * 1024 * 1024;

fn parse(content: &str) -> Result<ImportFile, ApplicationError> {
    if content.len() > MAX_IMPORT_BYTES {
        return Err(rejected(
            reason::VAULT_IMPORT_FILE_FAILED,
            "an export is a text file of at most 8 MB",
        ));
    }
    parse_import(content).map_err(vault_error)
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
        let content = Zeroizing::new(request.content);
        self.with_vault(true, move |vault| {
            let file = parse(&content)?;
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
            })
        })
        .await
    }

    /// Adds the file's new entries in one save.
    pub(crate) async fn import(
        &self,
        request: VaultImportRequestDto,
    ) -> Result<VaultImportResultDto, ApplicationError> {
        let content = Zeroizing::new(request.content);
        self.with_vault(true, move |vault| {
            let file = parse(&content)?;
            let added = vault.import(file.items).map_err(vault_error)?;
            Ok(VaultImportResultDto {
                added: u32::try_from(added).unwrap_or(u32::MAX),
            })
        })
        .await
    }
}
