//! Mapping provider, platform and stream errors to execution errors.
//!
//! Owns no locks.

use fm_operations::ExecutionError;

pub(super) fn copy_stream_error(error: std::io::Error) -> ExecutionError {
    fm_vfs::VfsError::Io {
        message: error.to_string(),
    }
    .into()
}

/// Codes a platform (trash) failure for the entry.
pub(super) fn platform_entry_error(
    entry: fm_vfs::EntryRef,
    error: &fm_platform::PlatformError,
) -> fm_operations::OperationEntryError {
    use fm_platform::PlatformError;
    let failure = fm_operations::OperationEntryError::new(entry, error.to_string());
    match error {
        PlatformError::Unsupported { .. } => failure.with_code("unsupportedCapability"),
        PlatformError::NotFound { .. } => failure.with_code("notFound"),
        PlatformError::AlreadyExists { .. } => failure.with_code("alreadyExists"),
        PlatformError::Io { message } | PlatformError::TimedOut { message } => failure
            .with_code(fm_operations::codes::entry_error::PLATFORM_FAILED)
            .with_param("detail", message),
    }
}

/// Codes an item failure demoted to a per-entry warning; only provider failures carry a code.
pub(super) fn execution_entry_error(
    entry: fm_vfs::EntryRef,
    error: &ExecutionError,
) -> fm_operations::OperationEntryError {
    match error {
        ExecutionError::Provider(error) => {
            fm_operations::OperationEntryError::from_vfs(entry, error)
        }
        ExecutionError::Coded(failure) => {
            let mut error = fm_operations::OperationEntryError::new(entry, failure.message.clone())
                .with_code(failure.code.clone());
            error.params = failure.params.clone();
            error
        }
        ExecutionError::Failed(detail) => {
            fm_operations::OperationEntryError::new(entry, error_text(detail))
                .with_code(fm_operations::codes::failure::OPERATION_FAILED)
                .with_param("detail", detail)
        }
        other => fm_operations::OperationEntryError::new(entry, other.to_string())
            .with_code(fm_operations::codes::failure::OPERATION_FAILED),
    }
}

pub(super) fn error_text(detail: &str) -> String {
    format!("operation execution failed: {detail}")
}
