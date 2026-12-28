use crate::rejection::{Rejection, reason};
use fm_archive::ArchiveFileSystemProvider;
use fm_domain::Location;
use fm_transport_dto::ArchiveSummaryResponseDto;
use fm_vfs::{ProviderCapabilities, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::files::folder_size::calculate_directory_stats;

pub(crate) async fn calculate_archive_summary(
    providers: &ProviderRegistry,
    archive_provider: &ArchiveFileSystemProvider,
    archive_file: Location,
) -> Result<ArchiveSummaryResponseDto, ApplicationError> {
    let location = match archive_file.provider_id.as_str() {
        "local" => local_archive_root(&archive_file)?,
        "archive" => Location::parse(&format!("{}!/", archive_file.uri))
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?,
        "sftp" | "ftp" | "ftps" | "onedrive" | "webdav" | "s3" => {
            fm_archive::remote_archive_root(&archive_file)
        }
        _ => return Err(unsupported_location()),
    };
    let provider = providers
        .resolve(&location)
        .map_err(ApplicationError::from)?;
    provider
        .capabilities_for(&location)
        .map_err(ApplicationError::from)?
        .require(ProviderCapabilities::LIST)
        .map_err(ApplicationError::from)?;

    let metadata = archive_provider.summary_metadata(&location).await?;
    let stats =
        calculate_directory_stats(provider.as_ref(), location, CancellationToken::new()).await?;
    Ok(ArchiveSummaryResponseDto {
        format: metadata.format.to_owned(),
        file_count: stats.file_count,
        directory_count: stats.directory_count,
        uncompressed_size: stats.total_bytes,
        compressed_size: metadata.compressed_size,
    })
}

/// The `archive://` root of a local archive file.
fn local_archive_root(file: &Location) -> Result<Location, ApplicationError> {
    let path = file
        .uri
        .strip_prefix("file://")
        .ok_or_else(unsupported_location)?;
    Location::parse(&format!("archive://{path}!/"))
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

fn unsupported_location() -> ApplicationError {
    ApplicationError::from(Rejection::new(
        reason::LOCAL_ARCHIVE_REQUIRED,
        "archive summary is not available for this location",
    ))
}
