//! Shared fixtures of the photo annotation tests.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{TimeZone, Utc};
use fm_domain::{EntryId, EntryKind, EntrySummary, Location};
use fm_vfs::{ProviderRegistry, VfsError};
use fm_vfs_local::LocalFileSystemProvider;
use fm_vfs_onedrive::fixture::GraphFixture;
use fm_vfs_onedrive::{
    GraphConfig, OneDriveAccessToken, OneDriveConnectionResolver, OneDriveFileSystemProvider,
    RetryPolicy,
};

pub(crate) const CONNECTION: &str = "11111111-1111-4111-8111-111111111111";

struct FixedResolver;

#[async_trait]
impl OneDriveConnectionResolver for FixedResolver {
    async fn resolve(&self, _connection_id: &str) -> Result<OneDriveAccessToken, VfsError> {
        Ok(OneDriveAccessToken::new("fixture-token".to_owned()))
    }
}

/// Local plus (when a fixture is given) OneDrive providers.
pub(crate) fn registry(fixture: Option<&GraphFixture>) -> ProviderRegistry {
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(LocalFileSystemProvider));
    if let Some(fixture) = fixture {
        let config = GraphConfig::new(
            url::Url::parse(&fixture.graph_base_url()).expect("fixture url"),
            RetryPolicy::for_tests(Duration::from_millis(5)),
            Duration::from_millis(15),
        );
        providers.register(Arc::new(OneDriveFileSystemProvider::with_config(
            Arc::new(FixedResolver),
            config,
        )));
    }
    providers
}

pub(crate) fn onedrive(path: &str) -> Location {
    Location::parse(&format!("onedrive://{CONNECTION}/{path}")).expect("onedrive location")
}

pub(crate) fn local(path: &std::path::Path) -> Location {
    Location::from_native_path(path).expect("native location")
}

pub(crate) fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        width,
        height,
        image::Rgb([10, 200, 30]),
    ));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode png");
    bytes
}

pub(crate) fn jpeg_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut noise = image::RgbImage::new(width, height);
    for (x, y, pixel) in noise.enumerate_pixels_mut() {
        *pixel = image::Rgb([
            (x * 7 % 256) as u8,
            (y * 5 % 256) as u8,
            ((x ^ y) % 256) as u8,
        ]);
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(noise)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .expect("encode jpeg");
    bytes
}

pub(crate) fn listed_file(
    parent: &Location,
    name: &str,
    size: u64,
    mtime_seconds: i64,
) -> EntrySummary {
    EntrySummary {
        id: EntryId::new(),
        location: parent.join(name).expect("child location"),
        name: name.to_owned(),
        kind: EntryKind::File,
        size: Some(size),
        modified_at: Utc.timestamp_opt(mtime_seconds, 0).single(),
        created_at: None,
        hidden: false,
        read_only: false,
        extension: name
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_owned()),
        mime_type: None,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    }
}

/// A sidecar with a description and tags, for the Lightroom-style cross-device case.
pub(crate) const SIDECAR_WITH_DESCRIPTION: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:description><rdf:Alt><rdf:li xml:lang="x-default">Dunes at dusk</rdf:li></rdf:Alt></dc:description>
  <dc:subject><rdf:Bag><rdf:li>beach</rdf:li><rdf:li>dusk</rdf:li></rdf:Bag></dc:subject>
 </rdf:Description></rdf:RDF></x:xmpmeta>"#;

pub(crate) const SIDECAR_TAGS_ONLY: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:subject><rdf:Bag><rdf:li>only-tag</rdf:li></rdf:Bag></dc:subject>
 </rdf:Description></rdf:RDF></x:xmpmeta>"#;

/// A remote provider (`slow://`) whose files stream forever, one small chunk at a time, for
/// cancellation tests.
pub(crate) struct SlowProvider;

#[async_trait]
impl fm_vfs::FileSystemProvider for SlowProvider {
    fn id(&self) -> fm_domain::ProviderId {
        fm_domain::ProviderId::new("slow")
    }

    fn capabilities(&self) -> fm_vfs::ProviderCapabilities {
        fm_vfs::ProviderCapabilities::READ
    }

    async fn list(
        &self,
        _location: &Location,
        _options: fm_vfs::ListOptions,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, VfsError> {
        Err(unsupported())
    }

    async fn metadata(
        &self,
        _entry: &fm_vfs::EntryRef,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, VfsError> {
        Err(unsupported())
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_vfs::EntryRef, VfsError> {
        Err(unsupported())
    }

    async fn rename(
        &self,
        _source: &fm_vfs::EntryRef,
        _destination: &Location,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_vfs::EntryRef, VfsError> {
        Err(unsupported())
    }

    async fn remove(
        &self,
        _entry: &fm_vfs::EntryRef,
        _options: fm_vfs::RemoveOptions,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<(), VfsError> {
        Err(unsupported())
    }

    async fn open_read(
        &self,
        _entry: &fm_vfs::EntryRef,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, VfsError> {
        use tokio::io::AsyncWriteExt;
        let (mut writer, reader) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            while writer.write_all(&[0_u8; 1024]).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        Ok(Box::pin(reader))
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: fm_vfs::WriteOptions,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, VfsError> {
        Err(unsupported())
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, VfsError> {
        Err(unsupported())
    }
}

fn unsupported() -> VfsError {
    VfsError::UnsupportedCapability {
        capability: fm_vfs::ProviderCapabilities::WRITE,
    }
}
