//! The names and coverage of a font file (task 0520).

use fm_domain::Location;
use fm_transport_dto::{FontInfoDto, ReadFontInfoRequestDto};
use fm_vfs::ProviderRegistry;

use crate::error::ApplicationError;
use crate::media::thumbnails::read_whole_file_within;

/// Largest font file read for its specimen.
const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;

pub(crate) async fn read_font_info(
    providers: &ProviderRegistry,
    request: ReadFontInfoRequestDto,
) -> Result<FontInfoDto, ApplicationError> {
    let location: Location = request.location.into();
    let bytes = read_whole_file_within(providers, &location, MAX_FONT_BYTES).await?;
    let info = tokio::task::spawn_blocking(move || fm_metadata::read_font_info(&bytes))
        .await
        .map_err(|_| ApplicationError::Internal)?
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    Ok(FontInfoDto {
        family: info.family,
        style: info.style,
        full_name: info.full_name,
        version: info.version,
        codepoints: info.codepoints,
        codepoint_count: info.codepoint_count,
    })
}

#[cfg(test)]
mod tests {
    use fm_vfs_local::LocalFileSystemProvider;

    use super::*;

    const TTF: &[u8] = include_bytes!("../../../fm-metadata/src/fixtures/procyon-test.ttf");

    async fn read(name: &str, content: &[u8]) -> Result<FontInfoDto, ApplicationError> {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join(name);
        std::fs::write(&path, content).expect("write fixture");
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(LocalFileSystemProvider));
        let location = Location::from_native_path(&path).expect("location");
        read_font_info(
            &providers,
            ReadFontInfoRequestDto {
                location: location.into(),
            },
        )
        .await
    }

    #[tokio::test]
    async fn preview_reads_a_font() {
        let info = read("test.ttf", TTF).await.expect("font");
        assert_eq!(info.family.as_deref(), Some("Procyon Test"));
        assert_eq!(info.codepoint_count, 4);
    }

    #[tokio::test]
    async fn preview_refuses_what_is_not_a_font() {
        assert!(matches!(
            read("test.ttf", b"not a font").await,
            Err(ApplicationError::InvalidRequest(_))
        ));
    }
}
