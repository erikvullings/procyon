//! Tests of the rendition service.

use std::io::Cursor;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use fm_metadata::{
    cmyk_tiff_for_tests, heif_with_jpeg_for_tests, psd_for_tests, tiff_16_bit_for_tests,
    tiff_with_previews_for_tests,
};
use fm_platform::FallbackPlatformAdapter;
use image::GenericImageView as _;

use super::*;
use crate::media::thumbnail_test_provider::CountingProvider;

struct Fixture {
    folder: tempfile::TempDir,
    provider: Arc<CountingProvider>,
    providers: ProviderRegistry,
    cache: Arc<ThumbnailCache>,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("folder");
        let provider = Arc::new(CountingProvider::default());
        let mut providers = ProviderRegistry::new();
        providers.register(provider.clone());
        let cache = Arc::new(ThumbnailCache::new(
            folder.path().join("cache"),
            64 * 1024 * 1024,
        ));
        Self {
            folder,
            provider,
            providers,
            cache,
        }
    }

    fn file(&self, name: &str, bytes: &[u8]) -> Location {
        let path = self.folder.path().join(name);
        std::fs::write(&path, bytes).expect("write");
        Location::from_native_path(&path).expect("location")
    }

    async fn render(
        &self,
        platform: Arc<dyn PlatformAdapter>,
        location: &Location,
        max_px: Option<u32>,
    ) -> Result<(u32, u32), ApplicationError> {
        let bytes = RenditionService::new(Arc::clone(&self.cache), platform)
            .render(&self.providers, location, max_px, RenditionFormat::Jpeg)
            .await?;
        Ok(image::load_from_memory(&bytes)
            .expect("decode")
            .dimensions())
    }

    async fn size(&self, location: &Location, max_px: Option<u32>) -> (u32, u32) {
        self.render(Arc::new(FallbackPlatformAdapter), location, max_px)
            .await
            .expect("a rendition")
    }
}

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(width, height, image::Rgb([0, 0, 255]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .expect("encode");
    bytes
}

/// A platform whose generator answers with a PNG, or too late.
struct Generator {
    answer: Option<Vec<u8>>,
    draws: bool,
    asked: Mutex<Vec<(std::path::PathBuf, u32)>>,
}

impl Generator {
    fn new(answer: Option<(u32, u32)>) -> Arc<Self> {
        let answer = answer.map(|(width, height)| {
            let mut bytes = Vec::new();
            image::RgbImage::new(width, height)
                .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
                .expect("encode");
            bytes
        });
        Arc::new(Self {
            answer,
            draws: true,
            asked: Mutex::new(Vec::new()),
        })
    }
}

impl PlatformAdapter for Generator {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::THUMBNAILS
    }

    fn can_thumbnail(&self, _: &Path) -> bool {
        self.draws
    }

    fn thumbnail(&self, path: &Path, max_size: u32) -> Result<Vec<u8>, PlatformError> {
        assert!(path.is_file(), "the generator is given a real file");
        self.asked
            .lock()
            .expect("lock")
            .push((path.to_path_buf(), max_size));
        self.answer.clone().ok_or(PlatformError::TimedOut {
            message: "slow".to_owned(),
        })
    }
}

#[tokio::test]
async fn every_format_comes_out_at_the_right_size_and_upright() {
    let fixture = Fixture::new();
    for (name, bytes, full, screen) in [
        (
            "a.tif",
            tiff_16_bit_for_tests(300, 200),
            (300, 200),
            (100, 67),
        ),
        ("b.tiff", cmyk_tiff_for_tests(64, 32, 6), (32, 64), (32, 64)),
        (
            "c.dng",
            tiff_with_previews_for_tests(&jpeg(160, 120), &jpeg(1024, 768), 6),
            (768, 1024),
            (75, 100),
        ),
        (
            "d.psd",
            psd_for_tests(600, 300, [1, 2, 3], true),
            (600, 300),
            (100, 50),
        ),
        (
            "e.heic",
            heif_with_jpeg_for_tests(&jpeg(320, 240), false, 1),
            (240, 320),
            (75, 100),
        ),
    ] {
        let location = fixture.file(name, &bytes);
        assert_eq!(fixture.size(&location, None).await, full, "{name}");
        assert_eq!(fixture.size(&location, Some(100)).await, screen, "{name}");
    }
}

#[tokio::test]
async fn a_second_request_reads_nothing() {
    let fixture = Fixture::new();
    let location = fixture.file("a.psd", &psd_for_tests(64, 64, [1, 2, 3], false));
    fixture.size(&location, None).await;
    assert!(fixture.provider.take_bytes() > 0);
    fixture.size(&location, None).await;
    assert_eq!(fixture.provider.take_bytes(), 0);
}

#[tokio::test]
async fn a_cached_rendition_does_not_wait_for_the_slow_ones() {
    let fixture = Fixture::new();
    let location = fixture.file("a.psd", &psd_for_tests(64, 64, [1, 2, 3], false));
    let service = RenditionService::new(
        Arc::clone(&fixture.cache),
        Arc::new(FallbackPlatformAdapter),
    );
    let render = || service.render(&fixture.providers, &location, None, RenditionFormat::Jpeg);
    render().await.expect("a rendition");

    let _busy = Arc::clone(&service.semaphore)
        .acquire_many_owned(MAX_CONCURRENT_RENDITIONS as u32)
        .await
        .expect("permits");
    tokio::time::timeout(std::time::Duration::from_secs(10), render())
        .await
        .expect("no permit is needed")
        .expect("the cached rendition");
}

#[tokio::test]
async fn a_provider_without_random_access_is_read_whole() {
    let fixture = Fixture::new();
    fixture
        .provider
        .no_random_access
        .store(true, Ordering::SeqCst);
    let location = fixture.file("a.tif", &tiff_16_bit_for_tests(30, 20));
    assert_eq!(fixture.size(&location, None).await, (30, 20));
}

#[tokio::test]
async fn heif_is_drawn_by_the_platform_and_a_timeout_is_not_cached() {
    let fixture = Fixture::new();
    let file = heif_with_jpeg_for_tests(&jpeg(160, 120), false, 0);
    let location = fixture.file("a.heic", &file);

    let slow = Generator::new(None);
    for _ in 0..2 {
        let size = fixture.render(slow.clone(), &location, None).await;
        assert_eq!(size.expect("the embedded JPEG"), (160, 120));
    }
    assert_eq!(slow.asked.lock().expect("lock").len(), 2);

    let works = Generator::new(Some((400, 300)));
    let size = fixture.render(works.clone(), &location, None).await;
    assert_eq!(size.expect("the platform's picture"), (400, 300));
    assert_eq!(works.asked.lock().expect("lock")[0].1, MAX_RENDITION_EDGE);
}

#[tokio::test]
async fn a_heif_that_is_not_local_reaches_the_platform_through_a_temporary_copy() {
    let fixture = Fixture::new();
    let path = fixture.folder.path().join("a.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).expect("zip"));
    writer
        .start_file("a.heic", zip::write::SimpleFileOptions::default())
        .expect("entry");
    writer.write_all(b"hevc").expect("content");
    writer.finish().expect("finish");
    let archived = Location::from_native_path(&path)
        .expect("location")
        .uri
        .replacen("file://", "archive://", 1);
    let location = Location::parse(&format!("{archived}!/a.heic")).expect("archive location");
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(fm_archive::ArchiveFileSystemProvider::new()));
    let generator = Generator::new(Some((40, 30)));

    RenditionService::new(Arc::clone(&fixture.cache), generator.clone())
        .render(&providers, &location, Some(2000), RenditionFormat::Jpeg)
        .await
        .expect("a rendition");

    let asked = generator.asked.lock().expect("lock");
    assert_eq!(asked[0].0.extension().expect("extension"), "heic");
    assert_ne!(asked[0].0, path);
    assert!(!asked[0].0.exists(), "the copy is gone");
}

#[tokio::test]
async fn no_copy_is_made_for_a_platform_that_cannot_draw_the_kind_of_file() {
    let fixture = Fixture::new();
    let file = heif_with_jpeg_for_tests(&jpeg(160, 120), false, 0);
    let location = fixture.file("a.heic", &file);
    let generator = Arc::new(Generator {
        answer: None,
        draws: false,
        asked: Mutex::new(Vec::new()),
    });

    let size = fixture.render(generator.clone(), &location, None).await;

    assert_eq!(size.expect("the embedded JPEG"), (160, 120));
    assert!(generator.asked.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn other_files_zero_sizes_and_damaged_pictures_are_refused() {
    let fixture = Fixture::new();
    let platform = || Arc::new(FallbackPlatformAdapter);
    let photo = fixture.file("a.jpg", &jpeg(4, 4));
    let damaged = fixture.file("b.psd", b"8BPS nothing");
    let good = fixture.file("c.psd", &psd_for_tests(4, 4, [1, 2, 3], false));
    for (location, max_px) in [(&photo, None), (&good, Some(0))] {
        assert!(matches!(
            fixture.render(platform(), location, max_px).await,
            Err(ApplicationError::InvalidRequest(_))
        ));
    }
    assert!(matches!(
        fixture.render(platform(), &damaged, None).await,
        Err(ApplicationError::NotFound)
    ));
}
