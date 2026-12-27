//! Tests of the thumbnail service.

use super::sources::AUDIO_PICTURE_PROBE_BYTES;
use super::*;
use fm_archive::ArchiveFileSystemProvider;
use fm_vfs_local::LocalFileSystemProvider;
use std::io::Cursor;
use std::sync::Arc;

fn providers() -> ProviderRegistry {
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(LocalFileSystemProvider));
    providers.register(Arc::new(ArchiveFileSystemProvider::new()));
    providers
}

fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    // Opaque on purpose: a plain photo, not a transparent logo (which is kept as PNG).
    let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        width,
        height,
        image::Rgba([10, 200, 30, 255]),
    ));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode fixture png");
    bytes
}

fn location_for(path: &std::path::Path) -> Location {
    Location::from_native_path(path).expect("native path to location")
}

#[tokio::test]
async fn a_photo_that_is_only_in_the_cloud_is_not_downloaded_for_a_thumbnail() {
    let dir = tempfile::tempdir().expect("temp dir");
    let photo = dir.path().join("photo.png");
    std::fs::write(&photo, png_bytes(200, 100)).expect("write fixture");
    let album = dir.path().join("album");
    std::fs::create_dir(&album).expect("album folder");
    std::fs::write(album.join("cover.png"), png_bytes(64, 64)).expect("write cover");
    let placeholders = Arc::new(
        crate::files::cloud_placeholder_test_provider::CloudPlaceholderProvider::default(),
    );
    let mut providers = ProviderRegistry::new();
    providers.register(placeholders.clone());

    // Formats read in parts must not fetch a placeholder either.
    let parts: Vec<_> = [
        "a.jpg", "b.mp4", "c.pdf", "d.dng", "e.heic", "f.docx", "g.psd",
    ]
    .map(|name| {
        let path = dir.path().join(name);
        std::fs::write(&path, png_bytes(64, 64)).expect("write fixture");
        location_for(&path)
    })
    .into();

    let service = ThumbnailService::new(dir.path().join("cache"));
    for location in [location_for(&photo), location_for(&album)]
        .into_iter()
        .chain(parts)
    {
        assert!(
            service
                .thumbnail(&providers, &location, ThumbnailSize::Small)
                .await
                .is_err(),
            "no thumbnail for {location:?}"
        );
    }
    assert_eq!(placeholders.reads(), 0, "nothing was downloaded");
}

/// A platform generator that draws a green square for any file it is asked about.
#[derive(Default)]
struct DrawingPlatform {
    asked: std::sync::Mutex<Vec<String>>,
    failing: bool,
    /// The first request gets no answer in time.
    stall_once: std::sync::atomic::AtomicBool,
}

impl fm_platform::PlatformAdapter for DrawingPlatform {
    fn capabilities(&self) -> fm_platform::PlatformCapabilities {
        fm_platform::PlatformCapabilities::THUMBNAILS
    }

    fn thumbnail(
        &self,
        path: &std::path::Path,
        _max_size: u32,
    ) -> Result<Vec<u8>, fm_platform::PlatformError> {
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        self.asked.lock().expect("lock").push(name);
        if self
            .stall_once
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Err(fm_platform::PlatformError::TimedOut {
                message: "too slow".to_owned(),
            });
        }
        if self.failing {
            return Err(fm_platform::PlatformError::Io {
                message: "no generator".to_owned(),
            });
        }
        Ok(png_bytes(512, 256))
    }
}

#[tokio::test]
async fn the_platform_draws_local_files_of_formats_it_adds_once() {
    let dir = tempfile::tempdir().expect("temp dir");
    let platform = Arc::new(DrawingPlatform::default());
    let service = ThumbnailService::new(dir.path().join("cache")).with_platform(platform.clone());
    let names = [
        "a.docx", "b.mkv", "c.heic", "d.pdf", "e.cr3", "f.psd", "g.mov",
    ];
    for name in names {
        let path = dir.path().join(name);
        std::fs::write(&path, name).expect("write fixture");
        for _ in 0..2 {
            let tile = service
                .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Small)
                .await
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let decoded = image::load_from_memory(&tile.bytes).expect("decode");
            assert_eq!((decoded.width(), decoded.height()), (64, 32), "{name}");
        }
    }
    assert_eq!(
        *platform.asked.lock().expect("lock"),
        names,
        "then the cache"
    );
}

#[tokio::test]
async fn formats_decoded_here_do_not_ask_the_platform() {
    let dir = tempfile::tempdir().expect("temp dir");
    let platform = Arc::new(DrawingPlatform::default());
    let service = ThumbnailService::new(dir.path().join("cache")).with_platform(platform.clone());
    let path = dir.path().join("photo.png");
    std::fs::write(&path, png_bytes(100, 100)).expect("write fixture");
    service
        .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Small)
        .await
        .expect("thumbnail");
    assert!(platform.asked.lock().expect("lock").is_empty());
}

#[tokio::test]
async fn without_a_platform_thumbnail_our_own_decoders_take_over() {
    let dir = tempfile::tempdir().expect("temp dir");
    let platform = Arc::new(DrawingPlatform {
        failing: true,
        ..DrawingPlatform::default()
    });
    let service = ThumbnailService::new(dir.path().join("cache")).with_platform(platform);
    let jpeg = {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(160, 120))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .expect("encode");
        bytes
    };
    let mut tiff = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::new(160, 120))
        .write_to(&mut Cursor::new(&mut tiff), image::ImageFormat::Tiff)
        .expect("encode");
    let mut bmp = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::new(160, 120))
        .write_to(&mut Cursor::new(&mut bmp), image::ImageFormat::Bmp)
        .expect("encode");
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="3"/>"#.to_vec();
    for (name, bytes) in [
        ("plain.tif", tiff),
        ("picture.bmp", bmp),
        ("drawing.svg", svg),
        (
            "design.psd",
            fm_metadata::psd_for_tests(160, 120, [1, 2, 3], true),
        ),
        (
            "photo.heic",
            fm_metadata::heif_with_jpeg_for_tests(&jpeg, true, 0),
        ),
        (
            "photo.avif",
            fm_metadata::heif_with_jpeg_for_tests(&jpeg, false, 0),
        ),
        (
            "raw.cr3",
            fm_metadata::cr3_with_preview_for_tests(&jpeg, &jpeg, 1),
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).expect("write fixture");
        let tile = service
            .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Small)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let decoded = image::load_from_memory(&tile.bytes).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), (64, 48), "{name}");
    }
}

#[tokio::test]
async fn a_format_nothing_can_draw_keeps_its_icon() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service = ThumbnailService::new(dir.path().join("cache"));
    for name in [
        "a.docx", "b.xlsx", "c.pptx", "d.mkv", "e.webm", "f.avi", "g.heic", "h.avif",
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, name).expect("write fixture");
        let error = service
            .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Medium)
            .await
            .expect_err(name);
        assert!(
            matches!(error, ApplicationError::NotFound),
            "{name}: {error}"
        );
    }
}

#[tokio::test]
async fn generates_a_thumbnail_for_a_plain_image_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("photo.png");
    std::fs::write(&target, png_bytes(200, 100)).expect("write fixture");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let thumbnail = service
        .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
        .await
        .expect("thumbnail must succeed");

    assert_eq!(thumbnail.content_type, "image/jpeg");
    let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
    assert!(decoded.width() <= ThumbnailSize::Small.max_dimension());
}

#[tokio::test]
async fn a_stale_jpeg_cached_before_transparency_support_is_not_served() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("logo.png");
    let mut logo = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 0, 0, 0]));
    for x in 20..44 {
        for y in 20..44 {
            logo.put_pixel(x, y, image::Rgba([250, 0, 0, 255]));
        }
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(logo)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode fixture png");
    std::fs::write(&target, &bytes).expect("write fixture");

    // What an older build left behind: a JPEG under the content-and-size-only key.
    let cache_directory = dir.path().join("cache");
    std::fs::create_dir_all(&cache_directory).expect("cache dir");
    let old_key = ThumbnailCache::cache_key(&bytes, ThumbnailSize::Small);
    std::fs::write(
        cache_directory.join(format!("{old_key}.jpg")),
        b"stale jpeg",
    )
    .expect("write stale entry");

    let service = ThumbnailService::new(cache_directory);
    let thumbnail = service
        .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
        .await
        .expect("thumbnail");

    assert_eq!(thumbnail.content_type, "image/png");
    assert_ne!(thumbnail.bytes, b"stale jpeg");
    // And a repeat request serves the new PNG from the cache with the right content type.
    let again = service
        .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
        .await
        .expect("cached thumbnail");
    assert_eq!(again.content_type, "image/png");
    assert_eq!(again.bytes, thumbnail.bytes);
}

#[tokio::test]
async fn a_photo_over_the_size_cap_gets_its_tile_from_the_embedded_preview() {
    let dir = tempfile::tempdir().expect("dir");
    let encode = |width: u32, height: u32, rgb: [u8; 3]| {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(width, height, image::Rgb(rgb)))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .expect("encode");
        bytes
    };
    let file = fm_metadata::jpeg_with_embedded_preview_for_tests(
        &encode(640, 480, [0, 0, 255]),
        &encode(160, 120, [255, 0, 0]),
    );
    let path = dir.path().join("big.jpg");
    std::fs::write(&path, &file).expect("write");
    // Padded past the 25 MB cap: only a range read of the start can serve this.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open")
        .set_len(MAX_SOURCE_BYTES + 1)
        .expect("pad");
    let service = ThumbnailService::new(dir.path().join("cache"));

    let thumbnail = service
        .thumbnail(&providers(), &location_for(&path), ThumbnailSize::Small)
        .await
        .expect("a thumbnail");

    let image = image::load_from_memory(&thumbnail.bytes)
        .expect("decode")
        .to_rgb8();
    let pixel = image.get_pixel(image.width() / 2, image.height() / 2);
    assert!(
        pixel.0[0] > 200 && pixel.0[2] < 60,
        "the red embedded preview"
    );
}

#[tokio::test]
async fn the_source_limit_is_a_setting_and_clearing_the_cache_empties_it() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("photo.png");
    std::fs::write(&path, png_bytes(300, 200)).expect("write");
    let service = ThumbnailService::new(dir.path().join("cache"));
    let providers = providers();

    // One MiB is plenty for this file; the setting is in whole MiB with a floor of one.
    service.configure(0, 1024);
    service
        .thumbnail(&providers, &location_for(&path), ThumbnailSize::Small)
        .await
        .expect("a thumbnail");
    let cached = std::fs::read_dir(dir.path().join("cache"))
        .expect("cache directory")
        .count();
    assert_eq!(cached, 1);

    assert!(service.clear_cache() > 0);

    assert_eq!(
        std::fs::read_dir(dir.path().join("cache"))
            .expect("cache directory")
            .count(),
        0
    );
}

#[tokio::test]
async fn a_second_request_for_the_same_file_hits_the_disk_cache() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("photo.png");
    std::fs::write(&target, png_bytes(64, 64)).expect("write fixture");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let location = location_for(&target);
    let first = service
        .thumbnail(&providers(), &location, ThumbnailSize::Medium)
        .await
        .expect("first generation");
    let second = service
        .thumbnail(&providers(), &location, ThumbnailSize::Medium)
        .await
        .expect("second, cached, generation");

    assert_eq!(first.bytes, second.bytes);
}

/// Task 0500: a hit is decided from the file's size and modification time, before any of its
/// bytes are read. The file is replaced by garbage of the same length with its old time: a
/// request that read it would fail to decode, one that does not returns the cached tile.
#[tokio::test]
async fn a_cache_hit_reads_no_source_bytes_and_a_new_time_misses() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("photo.png");
    let original = png_bytes(64, 64);
    std::fs::write(&target, &original).expect("write fixture");
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    let set_time = |time| {
        std::fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .and_then(|file| file.set_modified(time))
            .expect("set mtime");
    };
    set_time(time);
    let service = ThumbnailService::new(dir.path().join("cache"));
    let location = location_for(&target);
    let first = service
        .thumbnail(&providers(), &location, ThumbnailSize::Small)
        .await
        .expect("first");

    std::fs::write(&target, vec![0_u8; original.len()]).expect("replace");
    set_time(time);
    let hit = service
        .thumbnail(&providers(), &location, ThumbnailSize::Small)
        .await
        .expect("served from the cache without reading the file");
    assert_eq!(hit.bytes, first.bytes);

    set_time(time + std::time::Duration::from_secs(5));
    let miss = service
        .thumbnail(&providers(), &location, ThumbnailSize::Small)
        .await;
    assert_eq!(miss.unwrap_err(), ApplicationError::NotFound);
}

#[tokio::test]
async fn a_changed_file_produces_a_different_thumbnail_not_the_stale_cached_one() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("photo.png");
    std::fs::write(&target, png_bytes(64, 64)).expect("write fixture");
    let service = ThumbnailService::new(dir.path().join("cache"));
    let location = location_for(&target);
    let before = service
        .thumbnail(&providers(), &location, ThumbnailSize::Small)
        .await
        .expect("thumbnail before change");

    std::fs::write(&target, png_bytes(64, 32)).expect("overwrite fixture with different content");
    let after = service
        .thumbnail(&providers(), &location, ThumbnailSize::Small)
        .await
        .expect("thumbnail after change");

    let decoded_after = image::load_from_memory(&after.bytes).expect("decode after");
    assert_ne!(before.bytes, after.bytes);
    assert_eq!(decoded_after.width(), decoded_after.height() * 2);
}

#[tokio::test]
async fn a_folder_with_a_cover_file_is_thumbnailed_from_that_cover() {
    let dir = tempfile::tempdir().expect("temp dir");
    let album = dir.path().join("Abattoir Blues");
    std::fs::create_dir(&album).expect("album dir");
    std::fs::write(album.join("01 track.txt"), b"not art").expect("write decoy");
    std::fs::write(album.join("Cover.PNG"), png_bytes(80, 40)).expect("write cover");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let thumbnail = service
        .thumbnail(&providers(), &location_for(&album), ThumbnailSize::Small)
        .await
        .expect("folder thumbnail must succeed");

    let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
    assert_eq!(decoded.width(), decoded.height() * 2);
}

/// A silent 8 kHz WAV with `picture` embedded in an ID3v2 tag.
fn wav_with_cover(picture: Vec<u8>) -> Vec<u8> {
    use lofty::config::WriteOptions;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::{Tag, TagExt, TagType};

    let samples = 8000_u32;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + samples).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for field in [16_u32, 0x0001_0001, 8000, 8000, 0x0008_0001] {
        wav.extend_from_slice(&field.to_le_bytes());
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&samples.to_le_bytes());
    wav.extend(std::iter::repeat_n(128_u8, samples as usize));

    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("fixture.wav");
    std::fs::write(&path, wav).expect("write wav");
    let mut tag = Tag::new(TagType::Id3v2);
    tag.push_picture(
        Picture::unchecked(picture)
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to_path(&path, WriteOptions::default())
        .expect("write tag");
    std::fs::read(&path).expect("read back fixture")
}

#[tokio::test]
async fn a_folder_without_a_cover_file_uses_the_picture_embedded_in_its_first_track() {
    let dir = tempfile::tempdir().expect("temp dir");
    let album = dir.path().join("Murder Ballads");
    std::fs::create_dir(&album).expect("album dir");
    std::fs::write(
        album.join("01 intro.wav"),
        wav_with_cover(png_bytes(80, 40)),
    )
    .expect("write track");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let thumbnail = service
        .thumbnail(&providers(), &location_for(&album), ThumbnailSize::Small)
        .await
        .expect("embedded cover must be used");

    let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
    assert_eq!(decoded.width(), decoded.height() * 2);
}

#[tokio::test]
async fn an_audio_file_is_thumbnailed_from_its_embedded_picture() {
    let dir = tempfile::tempdir().expect("temp dir");
    let track = dir.path().join("song.wav");
    std::fs::write(&track, wav_with_cover(png_bytes(40, 80))).expect("write track");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let thumbnail = service
        .thumbnail(&providers(), &location_for(&track), ThumbnailSize::Small)
        .await
        .expect("embedded cover must be used");

    let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
    assert_eq!(decoded.height(), decoded.width() * 2);
}

#[tokio::test]
async fn a_picture_larger_than_the_first_read_is_still_found() {
    // Incompressible noise keeps the PNG above the 4 MiB first read.
    let mut noise = image::RgbImage::new(1300, 1100);
    let mut state = 0x2545_f491_u32;
    for pixel in noise.pixels_mut() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *pixel = image::Rgb([state as u8, (state >> 8) as u8, (state >> 16) as u8]);
    }
    let mut picture = Vec::new();
    image::DynamicImage::ImageRgb8(noise)
        .write_to(&mut Cursor::new(&mut picture), image::ImageFormat::Png)
        .expect("encode noise png");
    assert!(picture.len() > AUDIO_PICTURE_PROBE_BYTES);

    let dir = tempfile::tempdir().expect("temp dir");
    let track = dir.path().join("big.wav");
    std::fs::write(&track, wav_with_cover(picture)).expect("write track");

    let service = ThumbnailService::new(dir.path().join("cache"));
    service
        .thumbnail(&providers(), &location_for(&track), ThumbnailSize::Small)
        .await
        .expect("a large embedded picture must be found");
}

#[tokio::test]
async fn a_cover_file_beats_a_picture_embedded_in_a_track_and_names_follow_priority() {
    let dir = tempfile::tempdir().expect("temp dir");
    let album = dir.path().join("Album");
    std::fs::create_dir(&album).expect("album dir");
    std::fs::write(album.join("01.wav"), wav_with_cover(png_bytes(20, 20))).expect("track");
    std::fs::write(album.join("folder.png"), png_bytes(20, 40)).expect("folder art");
    std::fs::write(album.join("cover.png"), png_bytes(80, 20)).expect("cover art");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let thumbnail = service
        .thumbnail(&providers(), &location_for(&album), ThumbnailSize::Small)
        .await
        .expect("folder thumbnail");

    // cover.png (4:1) wins over folder.png (1:2) and the embedded square picture.
    let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
    assert_eq!(decoded.width(), decoded.height() * 4);
}

#[tokio::test]
async fn a_folder_without_any_artwork_is_not_found() {
    let dir = tempfile::tempdir().expect("temp dir");
    let folder = dir.path().join("Documents");
    std::fs::create_dir(&folder).expect("dir");
    std::fs::write(folder.join("notes.txt"), b"text").expect("file");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let error = service
        .thumbnail(&providers(), &location_for(&folder), ThumbnailSize::Small)
        .await
        .unwrap_err();

    assert_eq!(error, ApplicationError::NotFound);
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlinked_folder_is_not_probed_for_a_cover() {
    let dir = tempfile::tempdir().expect("temp dir");
    let real = dir.path().join("real");
    std::fs::create_dir(&real).expect("real dir");
    std::fs::write(real.join("cover.png"), png_bytes(40, 40)).expect("cover");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let error = service
        .thumbnail(&providers(), &location_for(&link), ThumbnailSize::Small)
        .await
        .unwrap_err();

    assert_eq!(error, ApplicationError::NotFound);
}

#[tokio::test]
async fn rejects_an_unsupported_extension_as_not_found() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("notes.txt");
    std::fs::write(&target, b"just text").expect("write fixture");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let error = service
        .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
        .await
        .unwrap_err();

    assert_eq!(error, ApplicationError::NotFound);
}

#[tokio::test]
async fn generates_a_thumbnail_from_the_first_page_of_a_cbz_archive() {
    let dir = tempfile::tempdir().expect("temp dir");
    let archive_path = dir.path().join("issue.cbz");
    let file = std::fs::File::create(&archive_path).expect("create cbz");
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file("002.png", zip::write::SimpleFileOptions::default())
        .expect("start second page");
    std::io::Write::write_all(&mut writer, &png_bytes(40, 40)).expect("write second page");
    writer
        .start_file("001.png", zip::write::SimpleFileOptions::default())
        .expect("start first page");
    std::io::Write::write_all(&mut writer, &png_bytes(80, 40)).expect("write first page");
    writer.finish().expect("finish cbz");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let thumbnail = service
        .thumbnail(
            &providers(),
            &location_for(&archive_path),
            ThumbnailSize::Small,
        )
        .await
        .expect("cbz thumbnail must succeed");

    // "001.png" sorts before "002.png": the thumbnail must be the 80x40
    // first page, not the 40x40 second page.
    let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
    assert_eq!(decoded.width(), decoded.height() * 2);
}

#[tokio::test]
async fn rejects_an_empty_cbz_archive_as_not_found() {
    let dir = tempfile::tempdir().expect("temp dir");
    let archive_path = dir.path().join("empty.cbz");
    let file = std::fs::File::create(&archive_path).expect("create cbz");
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file("readme.txt", zip::write::SimpleFileOptions::default())
        .expect("start non-image entry");
    std::io::Write::write_all(&mut writer, b"no pages here").expect("write entry");
    writer.finish().expect("finish cbz");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let error = service
        .thumbnail(
            &providers(),
            &location_for(&archive_path),
            ThumbnailSize::Small,
        )
        .await
        .unwrap_err();

    assert_eq!(error, ApplicationError::NotFound);
}

#[tokio::test]
async fn rejects_a_source_file_over_the_size_budget_without_decoding_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("huge.png");
    std::fs::File::create(&target)
        .expect("create fixture")
        .set_len(MAX_SOURCE_BYTES + 1)
        .expect("size fixture");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let error = service
        .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
        .await
        .unwrap_err();

    assert_eq!(error, ApplicationError::NotFound);
}

/// Strips a NAL unit's Annex-B start code (openh264's own `nal_unit()`
/// includes it as part of the slice) - same helper `fm-metadata`'s own
/// video fixture builder uses.
fn strip_start_code(nal: &[u8]) -> &[u8] {
    if let Some(stripped) = nal.strip_prefix(&[0, 0, 0, 1]) {
        stripped
    } else if let Some(stripped) = nal.strip_prefix(&[0, 0, 1]) {
        stripped
    } else {
        nal
    }
}

/// Encodes and muxes a minimal-but-real single-keyframe MP4, exercising
/// the extension-dispatch path (not just `fm-metadata`'s decoder
/// directly) end to end.
fn mp4_bytes(width: u32, height: u32) -> Vec<u8> {
    use openh264::encoder::Encoder;
    use openh264::formats::YUVBuffer;

    let mut encoder = Encoder::new().expect("create encoder");
    let yuv = YUVBuffer::new(width as usize, height as usize);
    let bitstream = encoder.encode(&yuv).expect("encode frame");

    let mut sps = Vec::new();
    let mut pps = Vec::new();
    let mut slice_nals: Vec<Vec<u8>> = Vec::new();
    for layer_index in 0..bitstream.num_layers() {
        let layer = bitstream.layer(layer_index).expect("layer must exist");
        for nal_index in 0..layer.nal_count() {
            let nal = strip_start_code(layer.nal_unit(nal_index).expect("nal must exist"));
            match nal[0] & 0x1F {
                7 => sps = nal.to_vec(),
                8 => pps = nal.to_vec(),
                _ => slice_nals.push(nal.to_vec()),
            }
        }
    }

    let avc_config = mp4::AvcConfig {
        width: width as u16,
        height: height as u16,
        seq_param_set: sps,
        pic_param_set: pps,
    };
    let mut sample_bytes = Vec::new();
    for nal in &slice_nals {
        sample_bytes.extend_from_slice(&(nal.len() as u32).to_be_bytes());
        sample_bytes.extend_from_slice(nal);
    }

    let mut out = Cursor::new(Vec::new());
    let config = mp4::Mp4Config {
        major_brand: str::parse("isom").expect("valid brand"),
        minor_version: 0,
        compatible_brands: vec![str::parse("isom").expect("valid brand")],
        timescale: 1000,
    };
    let mut writer = mp4::Mp4Writer::write_start(&mut out, &config).expect("write start");
    writer
        .add_track(&mp4::TrackConfig::from(avc_config))
        .expect("add track");
    writer
        .write_sample(
            1,
            &mp4::Mp4Sample {
                start_time: 0,
                duration: 1000,
                rendering_offset: 0,
                is_sync: true,
                bytes: sample_bytes.into(),
            },
        )
        .expect("write sample");
    writer.write_end().expect("write end");
    out.into_inner()
}

#[tokio::test]
async fn generates_a_thumbnail_for_an_mp4_video_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("clip.mp4");
    std::fs::write(&target, mp4_bytes(64, 64)).expect("write fixture");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let thumbnail = service
        .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Small)
        .await
        .expect("thumbnail must succeed");

    assert_eq!(thumbnail.content_type, "image/jpeg");
    image::load_from_memory(&thumbnail.bytes).expect("decode result");
}

/// Builds a minimal single-page PDF with one DCTDecode (JPEG) embedded
/// image, using `lopdf`'s own writer - same technique `fm-metadata`'s
/// own PDF fixture builder uses.
fn pdf_bytes(width: u32, height: u32) -> Vec<u8> {
    use lopdf::{Dictionary, Document, Object, Stream, dictionary};

    let jpeg = png_bytes(width, height);
    let jpeg = {
        let decoded = image::load_from_memory(&jpeg).expect("decode fixture png");
        let mut out = Vec::new();
        decoded
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
            .expect("encode fixture jpeg");
        out
    };

    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let image_dict: Dictionary = dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => i64::from(width),
        "Height" => i64::from(height),
        "ColorSpace" => "DeviceRGB",
        "BitsPerComponent" => 8,
        "Filter" => "DCTDecode",
    };
    let image_id = doc.add_object(Object::Stream(Stream::new(image_dict, jpeg)));
    let resources_id = doc.add_object(dictionary! {
        "XObject" => dictionary! { "Im1" => image_id },
    });
    let content_id = doc.add_object(Stream::new(dictionary! {}, Vec::new()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
        }),
    );
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);

    let mut buffer = Vec::new();
    doc.save_to(&mut buffer).expect("save fixture pdf");
    buffer
}

#[tokio::test]
async fn generates_a_thumbnail_for_a_pdf_with_an_embedded_image() {
    let dir = tempfile::tempdir().expect("temp dir");
    let target = dir.path().join("scan.pdf");
    std::fs::write(&target, pdf_bytes(120, 60)).expect("write fixture");

    let service = ThumbnailService::new(dir.path().join("cache"));
    let thumbnail = service
        .thumbnail(&providers(), &location_for(&target), ThumbnailSize::Medium)
        .await
        .expect("thumbnail must succeed");

    assert_eq!(thumbnail.content_type, "image/jpeg");
    let decoded = image::load_from_memory(&thumbnail.bytes).expect("decode result");
    assert_eq!(decoded.width(), decoded.height() * 2);
}

const MIB: u64 = 1024 * 1024;

fn counting() -> (
    Arc<crate::media::thumbnail_test_provider::CountingProvider>,
    ProviderRegistry,
) {
    let provider = Arc::new(crate::media::thumbnail_test_provider::CountingProvider::default());
    let mut providers = ProviderRegistry::new();
    providers.register(provider.clone());
    (provider, providers)
}

/// The `(offset, size)` of a top-level MP4 box.
fn mp4_box(bytes: &[u8], name: &[u8; 4]) -> (usize, usize) {
    let mut at = 0;
    loop {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("size")) as usize;
        if &bytes[at + 4..at + 8] == name {
            return (at, size);
        }
        at += size.max(8);
    }
}

/// Writes [`mp4_bytes`] (`moov` at the end) as a "faststart" file (`moov` before the media) whose `mdat` claims
/// `media_length` bytes; the file is extended sparsely to match.
fn write_faststart_mp4(path: &std::path::Path, media_length: u32) {
    let bytes = mp4_bytes(64, 64);
    let (ftyp_at, ftyp_size) = mp4_box(&bytes, b"ftyp");
    let (moov_at, moov_size) = mp4_box(&bytes, b"moov");
    let (mdat_at, mdat_size) = mp4_box(&bytes, b"mdat");
    let mut moov = bytes[moov_at..moov_at + moov_size].to_vec();
    let new_mdat_at = ftyp_size + moov_size;
    let table = moov
        .windows(4)
        .position(|window| window == b"stco")
        .expect("chunk offsets");
    let count = u32::from_be_bytes(moov[table + 8..table + 12].try_into().expect("count"));
    for index in 0..count as usize {
        let at = table + 12 + index * 4;
        let old = u32::from_be_bytes(moov[at..at + 4].try_into().expect("offset")) as usize;
        let new = (old - mdat_at + new_mdat_at) as u32;
        moov[at..at + 4].copy_from_slice(&new.to_be_bytes());
    }
    let mut file = bytes[ftyp_at..ftyp_at + ftyp_size].to_vec();
    file.extend_from_slice(&moov);
    file.extend_from_slice(&media_length.to_be_bytes());
    file.extend_from_slice(&bytes[mdat_at + 4..mdat_at + mdat_size]);
    std::fs::write(path, &file).expect("write mp4");
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_len(new_mdat_at as u64 + u64::from(media_length)))
        .expect("extend");
}

#[tokio::test]
async fn a_second_request_reads_no_bytes_and_a_new_revision_reads_again() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("photo.png");
    std::fs::write(&path, png_bytes(200, 100)).expect("write");
    let (provider, providers) = counting();
    let service = ThumbnailService::new(dir.path().join("cache"));
    let location = location_for(&path);
    let request = || service.thumbnail(&providers, &location, ThumbnailSize::Small);

    request().await.expect("first");
    assert!(provider.take_bytes() > 0);
    request().await.expect("second");
    assert_eq!(provider.take_bytes(), 0);

    *provider.revision.lock().expect("revision") = Some("v2".to_owned());
    request().await.expect("third");
    assert!(provider.take_bytes() > 0);
}

#[tokio::test]
async fn a_two_gigabyte_video_reads_only_its_index_and_one_keyframe() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("long.mp4");
    write_faststart_mp4(&path, 2 * 1024 * 1024 * 1024);
    let (provider, providers) = counting();
    let service = ThumbnailService::new(dir.path().join("cache"));

    let thumbnail = service
        .thumbnail(&providers, &location_for(&path), ThumbnailSize::Small)
        .await
        .expect("a thumbnail");

    image::load_from_memory(&thumbnail.bytes).expect("decode");
    let read = provider.take_bytes();
    assert!(read > 0 && read < 5 * MIB, "read {read} bytes");
}

#[tokio::test]
async fn a_video_with_its_index_at_the_end_is_read_in_parts_too() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("camera.mov");
    // Grow the media box of the writer's own layout, so `moov` stays behind it.
    let bytes = mp4_bytes(64, 64);
    let (mdat_at, mdat_size) = mp4_box(&bytes, b"mdat");
    let padding = 32 * MIB as usize;
    let mut file = bytes[..mdat_at + mdat_size].to_vec();
    file[mdat_at..mdat_at + 4].copy_from_slice(&((mdat_size + padding) as u32).to_be_bytes());
    file.resize(file.len() + padding, 0);
    file.extend_from_slice(&bytes[mdat_at + mdat_size..]);
    std::fs::write(&path, file).expect("write");
    let (provider, providers) = counting();
    let service = ThumbnailService::new(dir.path().join("cache"));

    service
        .thumbnail(&providers, &location_for(&path), ThumbnailSize::Small)
        .await
        .expect("a thumbnail");

    let read = provider.take_bytes();
    assert!(read < 5 * MIB, "read {read} bytes");
}

#[tokio::test]
async fn a_raw_photo_and_a_scanned_pdf_over_the_cap_are_read_in_parts() {
    let dir = tempfile::tempdir().expect("dir");
    let jpeg = {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            320,
            240,
            image::Rgb([0, 200, 0]),
        ))
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .expect("encode");
        bytes
    };
    let raw = dir.path().join("shot.dng");
    std::fs::write(
        &raw,
        fm_metadata::tiff_with_previews_for_tests(&jpeg, &jpeg, 1),
    )
    .expect("write");
    std::fs::OpenOptions::new()
        .write(true)
        .open(&raw)
        .and_then(|file| file.set_len(MAX_SOURCE_BYTES + MIB))
        .expect("pad");
    let pdf = dir.path().join("scan.pdf");
    std::fs::write(&pdf, scanned_pdf(&jpeg, MAX_SOURCE_BYTES as usize)).expect("write");
    let (provider, providers) = counting();
    let service = ThumbnailService::new(dir.path().join("cache"));

    for path in [&raw, &pdf] {
        service
            .thumbnail(&providers, &location_for(path), ThumbnailSize::Medium)
            .await
            .expect("a thumbnail");
        let read = provider.take_bytes();
        assert!(read > 0 && read < 5 * MIB, "{path:?}: read {read} bytes");
    }
}

/// A one-page scan followed by `padding` bytes that the first page does not use.
fn scanned_pdf(jpeg: &[u8], padding: usize) -> Vec<u8> {
    use lopdf::{Document, Object, Stream, dictionary};
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let image = doc.add_object(Object::Stream(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 320, "Height" => 240,
            "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8, "Filter" => "DCTDecode",
        },
        jpeg.to_vec(),
    )));
    let page = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages,
        "Resources" => dictionary! { "XObject" => dictionary! { "Im1" => image } },
    });
    doc.add_object(Stream::new(dictionary! {}, vec![b'x'; padding]));
    doc.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).expect("save");
    bytes
}

#[tokio::test]
async fn without_random_access_small_files_are_read_whole_and_large_ones_are_left() {
    let dir = tempfile::tempdir().expect("dir");
    let small = dir.path().join("clip.mp4");
    std::fs::write(&small, mp4_bytes(64, 64)).expect("write");
    let large = dir.path().join("long.mp4");
    write_faststart_mp4(&large, 64 * 1024 * 1024);
    let (provider, providers) = counting();
    provider
        .no_random_access
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let service = ThumbnailService::new(dir.path().join("cache"));

    service
        .thumbnail(&providers, &location_for(&small), ThumbnailSize::Small)
        .await
        .expect("read whole");
    provider.take_bytes();
    let refused = service
        .thumbnail(&providers, &location_for(&large), ThumbnailSize::Small)
        .await;

    assert_eq!(refused.unwrap_err(), ApplicationError::NotFound);
    assert_eq!(provider.take_bytes(), 0);
}

#[tokio::test]
async fn dropping_requests_frees_their_slots() {
    let dir = tempfile::tempdir().expect("dir");
    let (provider, providers) = counting();
    provider
        .stall
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let service = ThumbnailService::new(dir.path().join("cache"));
    let videos: Vec<_> = (0..MAX_CONCURRENT_GENERATIONS)
        .map(|index| {
            let path = dir.path().join(format!("{index}.mp4"));
            std::fs::write(&path, mp4_bytes(64, 64)).expect("write");
            location_for(&path)
        })
        .collect();
    let photo = dir.path().join("photo.png");
    std::fs::write(&photo, png_bytes(64, 64)).expect("write");

    // Every slot is taken by a request that never gets its bytes; the caller then gives up.
    let stalled = futures::future::join_all(
        videos
            .iter()
            .map(|video| service.thumbnail(&providers, video, ThumbnailSize::Small)),
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(200), stalled)
            .await
            .is_err()
    );

    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        service.thumbnail(&providers, &location_for(&photo), ThumbnailSize::Small),
    )
    .await
    .expect("a slot is free again")
    .expect("a thumbnail");
}

#[tokio::test]
async fn a_folder_cover_does_not_download_a_cloud_only_track() {
    let dir = tempfile::tempdir().expect("temp dir");
    let album = dir.path().join("album");
    std::fs::create_dir(&album).expect("album folder");
    std::fs::write(album.join("track.wav"), wav_with_cover(png_bytes(64, 64))).expect("write");
    let placeholders = Arc::new(
        crate::files::cloud_placeholder_test_provider::CloudPlaceholderProvider::default(),
    );
    let mut providers = ProviderRegistry::new();
    providers.register(placeholders.clone());

    let service = ThumbnailService::new(dir.path().join("cache"));
    let tile = service
        .thumbnail(&providers, &location_for(&album), ThumbnailSize::Small)
        .await;
    assert!(tile.is_err());
    assert_eq!(placeholders.reads(), 0, "nothing was downloaded");
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_to_a_cloud_only_file_is_not_followed_into_a_download() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().canonicalize().expect("canonical");
    let photo = root.join("photo.png");
    std::fs::write(&photo, png_bytes(64, 64)).expect("write");
    let link = root.join("link.png");
    std::os::unix::fs::symlink(&photo, &link).expect("link");
    let placeholders = Arc::new(
        crate::files::cloud_placeholder_test_provider::CloudPlaceholderProvider::only(photo),
    );
    let mut providers = ProviderRegistry::new();
    providers.register(placeholders.clone());

    let service = ThumbnailService::new(root.join("cache"));
    let tile = service
        .thumbnail(&providers, &location_for(&link), ThumbnailSize::Small)
        .await;
    assert!(tile.is_err());
    assert_eq!(placeholders.reads(), 0, "nothing was downloaded");
}

#[tokio::test]
async fn a_failure_is_remembered_until_the_file_changes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let (provider, providers) = counting();
    let path = dir.path().join("broken.png");
    std::fs::write(&path, b"not a picture").expect("write");
    let service = ThumbnailService::new(dir.path().join("cache"));
    let location = location_for(&path);
    let request = || service.thumbnail(&providers, &location, ThumbnailSize::Small);

    assert!(request().await.is_err());
    assert!(provider.take_bytes() > 0);
    assert!(request().await.is_err());
    assert_eq!(provider.take_bytes(), 0, "not read again");

    std::fs::write(&path, png_bytes(64, 64)).expect("write");
    assert!(request().await.is_ok());
}

#[tokio::test]
async fn a_platform_timeout_does_not_pin_the_weaker_picture() {
    let dir = tempfile::tempdir().expect("temp dir");
    let platform = Arc::new(DrawingPlatform::default());
    platform
        .stall_once
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let service = ThumbnailService::new(dir.path().join("cache")).with_platform(platform.clone());
    let mut jpeg = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::new(160, 120))
        .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .expect("encode");
    let path = dir.path().join("photo.heic");
    std::fs::write(&path, fm_metadata::heif_with_jpeg_for_tests(&jpeg, true, 0)).expect("write");

    let location = location_for(&path);
    let providers = providers();
    for expected in [(64, 48), (64, 32), (64, 32)] {
        let tile = service
            .thumbnail(&providers, &location, ThumbnailSize::Small)
            .await
            .expect("thumbnail");
        let decoded = image::load_from_memory(&tile.bytes).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), expected);
    }
    assert_eq!(platform.asked.lock().expect("lock").len(), 2);
}
