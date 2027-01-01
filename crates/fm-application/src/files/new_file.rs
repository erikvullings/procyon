//! Creating a file that holds content the person already has on screen (task 0567): a clipboard
//! entry or a tool's result. Nothing is ever replaced.

use base64::Engine as _;
use fm_vfs::ProviderRegistry;
use tokio_util::sync::CancellationToken;

use crate::ApplicationError;
use crate::media::image_metadata_edit::write_new;

/// The most one new file may hold.
pub(crate) const MAX_NEW_FILE_BYTES: usize = 20 * 1024 * 1024;

/// Writes `data_base64` to `location`, which must not exist yet.
pub(crate) async fn create_with_content(
    providers: &ProviderRegistry,
    location: &fm_domain::Location,
    data_base64: &str,
) -> Result<(), ApplicationError> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64)
        .map_err(|_| ApplicationError::InvalidRequest("the content is not base64".to_owned()))?;
    if bytes.len() > MAX_NEW_FILE_BYTES {
        return Err(ApplicationError::InvalidRequest(
            "the content is larger than 20 MiB".to_owned(),
        ));
    }
    // On Windows `name:stream` writes into an alternate data stream of an existing file.
    let name = location.uri.rsplit('/').next().unwrap_or_default();
    if cfg!(windows) && (name.contains(':') || name.to_ascii_lowercase().contains("%3a")) {
        return Err(ApplicationError::InvalidRequest(
            "the file name must not contain ':'".to_owned(),
        ));
    }
    let provider = providers.resolve(location)?;
    write_new(&provider, location, &bytes, &CancellationToken::new())
        .await
        .map_err(|error| match error {
            fm_operations::ExecutionError::Provider(error) => error.into(),
            other => ApplicationError::InvalidRequest(other.to_string()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_domain::Location;

    fn providers() -> ProviderRegistry {
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(fm_vfs_local::LocalFileSystemProvider));
        providers
    }

    fn encoded(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[tokio::test]
    async fn writes_the_content_to_a_new_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("clip.bin");
        let location = Location::from_native_path(&file).expect("location");

        create_with_content(&providers(), &location, &encoded(b"\x00clip"))
            .await
            .expect("created");

        assert_eq!(std::fs::read(file).expect("read"), b"\x00clip");
    }

    #[tokio::test]
    async fn never_replaces_an_existing_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("kept.txt");
        std::fs::write(&file, b"kept").expect("write");
        let location = Location::from_native_path(&file).expect("location");

        let result = create_with_content(&providers(), &location, &encoded(b"other")).await;

        assert!(matches!(
            result,
            Err(ApplicationError::DestinationAlreadyExists)
        ));
        assert_eq!(std::fs::read(file).expect("read"), b"kept");
    }

    #[tokio::test]
    async fn rejects_content_that_is_not_base64() {
        let dir = tempfile::tempdir().expect("temp dir");
        let location = Location::from_native_path(&dir.path().join("x")).expect("location");

        let result = create_with_content(&providers(), &location, "not base64!").await;

        assert!(matches!(result, Err(ApplicationError::InvalidRequest(_))));
        assert!(!dir.path().join("x").exists());
    }
}
