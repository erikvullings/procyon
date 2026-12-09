//! Reduced images for callers that need a bounded, downscaled copy of a photo in memory (task
//! 0424): the grid thumbnails of remote photo libraries and, later, the photo annotation job.
//!
//! A provider that advertises [`ProviderCapabilities::NATIVE_PREVIEW`] (OneDrive, via Graph
//! thumbnails) serves the reduced copy itself, so the original is never downloaded. Every other
//! provider, and an item the provider has no reduced copy for, falls back to reading the bytes
//! (bounded by [`MAX_SOURCE_BYTES`]) and downscaling them with `fm-metadata`. Nothing is written
//! to disk.

use fm_domain::{EntryId, Location};
use fm_metadata::{ThumbnailError, generate_image_preview};
use fm_vfs::{EntryRef, PreviewRequest, ProviderCapabilities, ProviderPreview, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::thumbnails::read_whole_file;

/// Where a reduced image came from, and so what it cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReducedImageSource {
    /// The provider served a reduced copy; the original was not read.
    Provider,
    /// The whole file was read and downscaled locally.
    FullFileFallback,
}

/// A reduced image held in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReducedImage {
    /// Encoded image bytes.
    pub bytes: Vec<u8>,
    /// MIME type of [`Self::bytes`].
    pub content_type: String,
    /// Pixel width when known without decoding.
    pub width: Option<u32>,
    /// Pixel height when known without decoding.
    pub height: Option<u32>,
    /// Which path produced the image.
    pub source: ReducedImageSource,
}

/// Whether the provider owning `location` can serve a reduced copy itself, so a caller can tell
/// beforehand whether [`read_reduced_image`] would have to read the full file.
///
/// A provider that has the capability may still lack a copy for one item, in which case
/// [`read_reduced_image`] reports [`ReducedImageSource::FullFileFallback`].
pub fn reduced_image_support(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<ReducedImageSource, ApplicationError> {
    let provider = providers.resolve(location)?;
    let capabilities = provider.capabilities_for(location)?;
    Ok(
        if capabilities.contains(ProviderCapabilities::NATIVE_PREVIEW) {
            ReducedImageSource::Provider
        } else {
            ReducedImageSource::FullFileFallback
        },
    )
}

/// Asks the provider for its own reduced copy: `None` when it has no such capability or no copy
/// of this item.
pub(crate) async fn provider_preview(
    providers: &ProviderRegistry,
    location: &Location,
    max_edge: u32,
    cancellation: &CancellationToken,
) -> Result<Option<ProviderPreview>, ApplicationError> {
    if reduced_image_support(providers, location)? != ReducedImageSource::Provider {
        return Ok(None);
    }
    let provider = providers.resolve(location)?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    Ok(provider
        .read_preview(&entry, PreviewRequest::new(max_edge), cancellation.clone())
        .await?)
}

/// Returns an image whose longest edge is at most `max_edge` pixels (clamped to
/// [`fm_vfs::MAX_PREVIEW_EDGE`]), from the provider when it can and from the full file otherwise.
pub async fn read_reduced_image(
    providers: &ProviderRegistry,
    location: &Location,
    max_edge: u32,
    cancellation: &CancellationToken,
) -> Result<ReducedImage, ApplicationError> {
    let max_edge = PreviewRequest::new(max_edge).max_edge;
    if let Some(preview) = provider_preview(providers, location, max_edge, cancellation).await? {
        return Ok(ReducedImage {
            bytes: preview.bytes,
            content_type: preview.content_type,
            width: preview.width,
            height: preview.height,
            source: ReducedImageSource::Provider,
        });
    }

    let bytes = read_whole_file(providers, location).await?;
    let generated = tokio::task::spawn_blocking(move || generate_image_preview(&bytes, max_edge))
        .await
        .map_err(|_| ApplicationError::Internal)?
        .map_err(|_: ThumbnailError| ApplicationError::NotFound)?;
    Ok(ReducedImage {
        bytes: generated.bytes,
        content_type: generated.content_type.to_owned(),
        width: None,
        height: None,
        source: ReducedImageSource::FullFileFallback,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::Arc;
    use std::time::Duration;

    use async_trait::async_trait;
    use fm_metadata::ThumbnailSize;
    use fm_vfs::VfsError;
    use fm_vfs_local::LocalFileSystemProvider;
    use fm_vfs_onedrive::fixture::GraphFixture;
    use fm_vfs_onedrive::{
        GraphConfig, OneDriveAccessToken, OneDriveConnectionResolver, OneDriveFileSystemProvider,
        RetryPolicy,
    };

    use super::*;
    use crate::media::thumbnails::ThumbnailService;

    const CONNECTION: &str = "11111111-1111-4111-8111-111111111111";

    struct FixedResolver;

    #[async_trait]
    impl OneDriveConnectionResolver for FixedResolver {
        async fn resolve(&self, _connection_id: &str) -> Result<OneDriveAccessToken, VfsError> {
            Ok(OneDriveAccessToken::new("fixture-token".to_owned()))
        }
    }

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            width,
            height,
            image::Rgb([10, 200, 30]),
        ));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("encode fixture png");
        bytes
    }

    fn registry(fixture: &GraphFixture) -> ProviderRegistry {
        let config = GraphConfig::new(
            url::Url::parse(&fixture.graph_base_url()).expect("fixture url"),
            RetryPolicy::for_tests(Duration::from_millis(5)),
            Duration::from_millis(15),
        );
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        providers.register(Arc::new(OneDriveFileSystemProvider::with_config(
            Arc::new(FixedResolver),
            config,
        )));
        providers
    }

    fn photo_location() -> Location {
        Location::parse(&format!("onedrive://{CONNECTION}/photo.png")).expect("onedrive location")
    }

    async fn fixture_with_photo(with_thumbnail: bool) -> GraphFixture {
        let fixture = GraphFixture::start().await;
        fixture
            .create_file("", "photo.png", &png_bytes(1600, 800))
            .await;
        if with_thumbnail {
            fixture
                .set_thumbnail("photo.png", &png_bytes(512, 256), "image/png", 512, 256)
                .await;
        }
        fixture
    }

    #[tokio::test]
    async fn support_is_reported_per_provider() {
        let fixture = GraphFixture::start().await;
        let providers = registry(&fixture);
        let dir = tempfile::tempdir().expect("temp dir");
        let local = Location::from_native_path(&dir.path().join("x.png")).expect("native location");

        assert_eq!(
            reduced_image_support(&providers, &photo_location()).unwrap(),
            ReducedImageSource::Provider
        );
        assert_eq!(
            reduced_image_support(&providers, &local).unwrap(),
            ReducedImageSource::FullFileFallback
        );
    }

    #[tokio::test]
    async fn onedrive_serves_the_reduced_copy_without_downloading_the_original() {
        let fixture = fixture_with_photo(true).await;
        let providers = registry(&fixture);

        let image = read_reduced_image(
            &providers,
            &photo_location(),
            512,
            &CancellationToken::new(),
        )
        .await
        .expect("reduced image");

        assert_eq!(image.source, ReducedImageSource::Provider);
        assert_eq!((image.width, image.height), (Some(512), Some(256)));
        assert!(
            fixture
                .transfer_requests()
                .await
                .iter()
                .all(|request| request.path.starts_with("/thumbnail/"))
        );
    }

    #[tokio::test]
    async fn an_item_without_a_provider_copy_falls_back_to_the_full_file_and_downscales() {
        let fixture = fixture_with_photo(false).await;
        let providers = registry(&fixture);

        let image = read_reduced_image(
            &providers,
            &photo_location(),
            400,
            &CancellationToken::new(),
        )
        .await
        .expect("reduced image");

        assert_eq!(image.source, ReducedImageSource::FullFileFallback);
        let decoded = image::load_from_memory(&image.bytes).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), (400, 200));
    }

    #[tokio::test]
    async fn a_local_file_is_read_and_downscaled_in_memory() {
        let fixture = GraphFixture::start().await;
        let providers = registry(&fixture);
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("photo.png");
        std::fs::write(&path, png_bytes(1000, 500)).expect("write fixture");

        let image = read_reduced_image(
            &providers,
            &Location::from_native_path(&path).expect("native location"),
            250,
            &CancellationToken::new(),
        )
        .await
        .expect("reduced image");

        assert_eq!(image.source, ReducedImageSource::FullFileFallback);
        let decoded = image::load_from_memory(&image.bytes).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), (250, 125));
    }

    #[tokio::test]
    async fn the_grid_thumbnail_of_a_onedrive_photo_does_not_download_the_original() {
        let fixture = fixture_with_photo(true).await;
        let providers = registry(&fixture);
        let cache = tempfile::tempdir().expect("temp dir");

        let thumbnail = ThumbnailService::new(cache.path())
            .thumbnail(&providers, &photo_location(), ThumbnailSize::Medium)
            .await
            .expect("thumbnail");

        let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode");
        assert!(decoded.width() <= ThumbnailSize::Medium.max_dimension());
        assert!(
            fixture
                .transfer_requests()
                .await
                .iter()
                .all(|request| request.path.starts_with("/thumbnail/"))
        );
    }
}
