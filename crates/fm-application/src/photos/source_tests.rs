//! Tests of the photo source classification in the annotation job, the filter query and the
//! "this is mine" mark (task 0431).

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use fm_domain::Location;
use fm_metadata::{ContentSignals, PhotoSource, RULE_TABLE_VERSION};

use super::job::{
    PhotoAnnotationService, PhotoConsent, PhotoJobConfig, PhotoJobOptions, PhotoJobStatus,
};
use super::model::PhotoCapture;
use super::source::{ContentSignalSource, SourceStage, SourceVerdict, read_capture};
use super::source_store::{SOURCE_STAGE, SourceFilter};
use super::stage::AnnotationStage;
use super::store::PhotoAnnotationStore;
use super::test_support::{local, png_bytes, registry};

const T0_SECONDS: u64 = 1_700_000_000;

struct AllowAll;

impl PhotoConsent for AllowAll {
    fn allows(&self, _folder: &Location) -> bool {
        true
    }
}

/// Allows everything except the folders whose URI ends with the suffix.
struct DenyFolder(String);

impl PhotoConsent for DenyFolder {
    fn allows(&self, folder: &Location) -> bool {
        !folder.uri.ends_with(&self.0)
    }
}

struct FixedContent(ContentSignals);

#[async_trait]
impl ContentSignalSource for FixedContent {
    async fn signals(&self, _photo: &Location) -> Option<ContentSignals> {
        Some(self.0)
    }
}

type ExifEntry = (u16, u16, u32, Vec<u8>);

/// Entries of the main IFD and of the EXIF sub-IFD (where exposure lives in real files).
struct ExifBlock {
    main: Vec<ExifEntry>,
    exif_ifd: Vec<ExifEntry>,
}

fn ifd_bytes(entries: &[ExifEntry], data: &mut Vec<u8>, data_start: usize) -> Vec<u8> {
    let mut ifd = (entries.len() as u16).to_be_bytes().to_vec();
    for (tag, kind, count, bytes) in entries {
        ifd.extend(tag.to_be_bytes());
        ifd.extend(kind.to_be_bytes());
        ifd.extend(count.to_be_bytes());
        if bytes.len() <= 4 {
            let mut inline = bytes.clone();
            inline.resize(4, 0);
            ifd.extend(inline);
        } else {
            ifd.extend(((data_start + data.len()) as u32).to_be_bytes());
            data.extend(bytes);
            if data.len() % 2 == 1 {
                data.push(0);
            }
        }
    }
    ifd.extend(0_u32.to_be_bytes());
    ifd
}

/// A solid-colour (so small) JPEG, with an EXIF block when `exif` has entries.
fn jpeg(width: u32, height: u32, exif: &ExifBlock) -> Vec<u8> {
    let mut image = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        width,
        height,
        image::Rgb([40, 90, 200]),
    ))
    .write_to(&mut Cursor::new(&mut image), image::ImageFormat::Jpeg)
    .expect("jpeg");
    if exif.main.is_empty() && exif.exif_ifd.is_empty() {
        return image;
    }
    let mut main = exif.main.clone();
    let main_len = 2 + (main.len() + 1) * 12 + 4;
    let sub_offset = 8 + main_len;
    main.push((0x8769, 4, 1, (sub_offset as u32).to_be_bytes().to_vec()));
    let sub_len = 2 + exif.exif_ifd.len() * 12 + 4;
    let data_start = 8 + main_len + sub_len;
    let mut data = Vec::new();
    let main_ifd = ifd_bytes(&main, &mut data, data_start);
    let sub_ifd = ifd_bytes(&exif.exif_ifd, &mut data, data_start);
    let mut tiff = b"MM\0*\0\0\0\x08".to_vec();
    tiff.extend(main_ifd);
    tiff.extend(sub_ifd);
    tiff.extend(data);
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend(((app1.len() + 2) as u16).to_be_bytes());
    out.extend(app1);
    out.extend(&image[2..]);
    out
}

fn no_exif() -> ExifBlock {
    ExifBlock {
        main: Vec::new(),
        exif_ifd: Vec::new(),
    }
}

fn camera_exif() -> ExifBlock {
    let mut exposure = 1_u32.to_be_bytes().to_vec();
    exposure.extend(125_u32.to_be_bytes());
    ExifBlock {
        main: vec![
            (0x010F, 2, 6, b"Canon\0".to_vec()),
            (0x0110, 2, 6, b"EOS R\0".to_vec()),
        ],
        exif_ifd: vec![(0x829A, 5, 1, exposure)],
    }
}

struct Harness {
    dir: tempfile::TempDir,
    store: Arc<PhotoAnnotationStore>,
}

fn harness() -> Harness {
    let dir = tempfile::tempdir().expect("temp dir");
    Harness {
        store: Arc::new(PhotoAnnotationStore::open(&dir.path().join("semantic")).expect("store")),
        dir,
    }
}

impl Harness {
    fn root(&self) -> PathBuf {
        let root = self.dir.path().join("sync");
        std::fs::create_dir_all(&root).expect("root");
        root
    }

    fn photo(&self, relative: &str) -> Location {
        local(&self.root().join(relative))
    }

    fn write(&self, relative: &str, bytes: &[u8], minutes: u64) {
        let path = self.root().join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(&path, bytes).expect("photo");
        std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open")
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(T0_SECONDS + minutes * 60))
            .expect("mtime");
    }

    fn service(&self, content: Option<ContentSignals>) -> PhotoAnnotationService {
        let mut stage = SourceStage::new(Arc::clone(&self.store));
        if let Some(content) = content {
            stage = stage.with_content(Arc::new(FixedContent(content)));
        }
        let stages: Vec<Arc<dyn AnnotationStage>> = vec![Arc::new(stage)];
        PhotoAnnotationService::new(
            Arc::new(registry(None)),
            Arc::clone(&self.store),
            Arc::new(AllowAll),
            stages,
            PhotoJobConfig {
                concurrency: 3,
                read_embedded_xmp: false,
                deferred_concurrency: 1,
                temp_dir: self.dir.path().join("tmp"),
            },
        )
    }

    async fn run(&self, service: &PhotoAnnotationService) {
        let id = service
            .start_with(local(&self.root()), PhotoJobOptions { captions: false })
            .expect("start");
        for _ in 0..800 {
            let progress = service.progress(id).expect("progress");
            if progress.status != PhotoJobStatus::Running {
                assert_eq!(progress.failed, 0, "no photo failed");
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the job did not finish");
    }

    fn source(&self, relative: &str) -> PhotoSource {
        self.store
            .source_of(&self.photo(relative))
            .expect("store")
            .expect("classified")
            .source
    }

    fn query(&self, filter: &SourceFilter) -> Vec<String> {
        self.store
            .query_sources(filter, &AllowAll, 0, 100)
            .expect("query")
            .photos
            .iter()
            .map(|photo| photo.location.name().expect("name"))
            .collect()
    }

    /// A folder with every kind of photo, written out of name order.
    fn mixed_folder(&self) {
        self.write(
            "Camera Roll/IMG_7003.JPG",
            &jpeg(640, 480, &camera_exif()),
            6,
        );
        self.write(
            "Camera Roll/IMG-20230504-WA0001.jpg",
            &jpeg(1280, 960, &no_exif()),
            5,
        );
        self.write("Camera Roll/scan.jpg", &jpeg(300, 200, &no_exif()), 4);
        self.write("Camera Roll/IMG_7002.JPG", &jpeg(1600, 1200, &no_exif()), 3);
        self.write(
            "Camera Roll/Screenshot_20230504-101112.png",
            &png_bytes(400, 300),
            2,
        );
        self.write(
            "Camera Roll/IMG_7001.JPG",
            &jpeg(640, 480, &camera_exif()),
            1,
        );
    }
}

fn messaging_filter() -> SourceFilter {
    SourceFilter {
        sources: vec![PhotoSource::Messaging],
        ..SourceFilter::default()
    }
}

#[tokio::test]
async fn a_mixed_folder_is_classified_per_photo_with_its_evidence() {
    let h = harness();
    h.mixed_folder();

    h.run(&h.service(None)).await;

    assert_eq!(
        h.source("Camera Roll/IMG-20230504-WA0001.jpg"),
        PhotoSource::Messaging
    );
    assert_eq!(h.source("Camera Roll/IMG_7001.JPG"), PhotoSource::Camera);
    assert_eq!(h.source("Camera Roll/IMG_7003.JPG"), PhotoSource::Camera);
    assert_eq!(
        h.source("Camera Roll/Screenshot_20230504-101112.png"),
        PhotoSource::Screenshot
    );
    // iOS WhatsApp: no WA name, stripped EXIF, 1600 long edge, small file.
    assert_eq!(h.source("Camera Roll/IMG_7002.JPG"), PhotoSource::Messaging);
    assert_eq!(h.source("Camera Roll/scan.jpg"), PhotoSource::Unknown);

    let ios = h
        .store
        .source_of(&h.photo("Camera Roll/IMG_7002.JPG"))
        .expect("store")
        .expect("classified");
    assert_eq!(ios.rule_version, RULE_TABLE_VERSION);
    assert!(ios.size_bytes.is_some_and(|size| size > 0));
    let rules: Vec<&str> = ios.evidence.iter().map(|e| e.rule.as_str()).collect();
    assert!(rules.contains(&"exif-stripped-messaging-edge"));
    assert!(ios.evidence.iter().all(|e| !e.strong));
}

#[tokio::test]
async fn an_unchanged_rerun_does_not_classify_again() {
    let h = harness();
    h.mixed_folder();
    h.run(&h.service(None)).await;
    let photo = h.photo("Camera Roll/scan.jpg");
    let marker = SourceVerdict {
        source: PhotoSource::Camera,
        evidence: Vec::new(),
        rule_version: RULE_TABLE_VERSION,
        size_bytes: Some(1),
        capture: PhotoCapture::default(),
    };
    h.store.set_source(&photo, &marker).expect("set");

    h.run(&h.service(None)).await;

    assert_eq!(h.source("Camera Roll/scan.jpg"), PhotoSource::Camera);
}

#[tokio::test]
async fn a_new_rule_table_version_classifies_every_photo_again() {
    let h = harness();
    h.mixed_folder();
    h.run(&h.service(None)).await;
    let photo = h.photo("Camera Roll/scan.jpg");
    h.store
        .set_source(
            &photo,
            &SourceVerdict {
                source: PhotoSource::Camera,
                evidence: Vec::new(),
                rule_version: 0,
                size_bytes: None,
                capture: PhotoCapture::default(),
            },
        )
        .expect("set");
    // What an older build stored as the fingerprint.
    h.store
        .reset_stage_on_new_fingerprint(SOURCE_STAGE, "rules-v0")
        .expect("fingerprint");

    h.run(&h.service(None)).await;

    let after = h.store.source_of(&photo).expect("store").expect("row");
    assert_eq!(after.source, PhotoSource::Unknown);
    assert_eq!(after.rule_version, RULE_TABLE_VERSION);
}

#[tokio::test]
async fn content_scores_corroborate_a_weak_signal_but_never_beat_camera_exif() {
    let h = harness();
    // forward.jpg has one weak rule (a messaging long edge); the content score is the second.
    h.write("a/forward.jpg", &jpeg(2560, 1000, &no_exif()), 1);
    // holiday.jpg has camera EXIF, which is strong.
    h.write("a/holiday.jpg", &jpeg(2560, 1000, &camera_exif()), 2);
    let content = ContentSignals {
        messaging: Some(0.6),
        screenshot: None,
    };

    h.run(&h.service(Some(content))).await;

    let holiday = h
        .store
        .source_of(&h.photo("a/holiday.jpg"))
        .expect("store")
        .expect("row");
    assert_eq!(
        holiday.source,
        PhotoSource::Camera,
        "{:?}",
        holiday.evidence
    );
    let forwarded = h
        .store
        .source_of(&h.photo("a/forward.jpg"))
        .expect("store")
        .expect("row");
    assert_eq!(forwarded.source, PhotoSource::Messaging);
    assert!(
        forwarded
            .evidence
            .iter()
            .any(|e| e.rule == "content-messaging")
    );
}

#[tokio::test]
async fn the_filter_lists_by_source_folder_and_date_newest_first_with_totals() {
    let h = harness();
    h.mixed_folder();
    h.write(
        "Other/IMG-20230601-WA0007.jpg",
        &jpeg(1280, 960, &no_exif()),
        10,
    );
    h.write(
        "Other/deep/IMG-20230602-WA0008.jpg",
        &jpeg(1280, 960, &no_exif()),
        20,
    );
    h.run(&h.service(None)).await;
    let messaging = messaging_filter();

    // Newest first, whatever the listing order.
    assert_eq!(
        h.query(&messaging),
        vec![
            "IMG-20230602-WA0008.jpg",
            "IMG-20230601-WA0007.jpg",
            "IMG-20230504-WA0001.jpg",
            "IMG_7002.JPG"
        ]
    );
    let other = SourceFilter {
        folder: Some(h.photo("Other")),
        ..messaging.clone()
    };
    assert_eq!(h.query(&other), vec!["IMG-20230601-WA0007.jpg"]);
    let recursive = SourceFilter {
        recursive: true,
        ..other
    };
    assert_eq!(
        h.query(&recursive),
        vec!["IMG-20230602-WA0008.jpg", "IMG-20230601-WA0007.jpg"]
    );
    let dated = SourceFilter {
        from_ms: Some(i64::try_from(T0_SECONDS + 4 * 60).expect("secs") * 1000),
        to_ms: Some(i64::try_from(T0_SECONDS + 15 * 60).expect("secs") * 1000),
        ..messaging.clone()
    };
    assert_eq!(
        h.query(&dated),
        vec!["IMG-20230601-WA0007.jpg", "IMG-20230504-WA0001.jpg"]
    );
    let two_sources = SourceFilter {
        sources: vec![PhotoSource::Screenshot, PhotoSource::Camera],
        folder: Some(h.photo("Camera Roll")),
        ..SourceFilter::default()
    };
    assert_eq!(h.query(&two_sources).len(), 3);

    // Pages and totals cover everything that matched.
    let page = h
        .store
        .query_sources(&messaging, &AllowAll, 1, 2)
        .expect("page");
    assert_eq!(page.photos.len(), 2);
    assert_eq!(
        page.photos[0].location.name().expect("name"),
        "IMG-20230601-WA0007.jpg"
    );
    assert_eq!(page.total_count, 4);
    let all_sizes: u64 = h
        .store
        .query_sources(&messaging, &AllowAll, 0, 100)
        .expect("all")
        .photos
        .iter()
        .map(|photo| photo.size_bytes.expect("size"))
        .sum();
    assert_eq!(page.total_size_bytes, all_sizes);
    assert!(all_sizes > 0);
}

#[tokio::test]
async fn a_folder_without_consent_is_not_listed_and_not_counted() {
    let h = harness();
    h.write(
        "keep/IMG-20230504-WA0001.jpg",
        &jpeg(1280, 960, &no_exif()),
        1,
    );
    h.write(
        "private/IMG-20230504-WA0002.jpg",
        &jpeg(1280, 960, &no_exif()),
        2,
    );
    h.run(&h.service(None)).await;

    let page = h
        .store
        .query_sources(
            &SourceFilter::default(),
            &DenyFolder("/private".to_owned()),
            0,
            10,
        )
        .expect("page");

    assert_eq!(page.total_count, 1);
    assert_eq!(
        page.photos[0].location,
        h.photo("keep/IMG-20230504-WA0001.jpg")
    );
}

#[tokio::test]
async fn this_is_mine_excludes_the_photo_through_reclassification_moves_and_deletes() {
    let h = harness();
    h.write(
        "pics/IMG-20230504-WA0001.jpg",
        &jpeg(1280, 960, &no_exif()),
        1,
    );
    h.write(
        "pics/IMG-20230504-WA0002.jpg",
        &jpeg(1280, 960, &no_exif()),
        2,
    );
    h.run(&h.service(None)).await;
    let messaging = messaging_filter();
    let mine = h.photo("pics/IMG-20230504-WA0002.jpg");
    assert_eq!(
        h.store
            .mark_mine(std::slice::from_ref(&mine))
            .expect("mark"),
        1
    );
    assert_eq!(h.query(&messaging), vec!["IMG-20230504-WA0001.jpg"]);
    let with_mine = SourceFilter {
        include_mine: true,
        ..messaging.clone()
    };
    assert_eq!(h.query(&with_mine).len(), 2);
    assert!(h.store.source_of(&mine).expect("store").expect("row").mine);

    // A new rule table classifies again; the mark survives.
    h.store
        .reset_stage_on_new_fingerprint(SOURCE_STAGE, "rules-v0")
        .expect("fingerprint");
    h.run(&h.service(None)).await;
    assert_eq!(h.query(&messaging), vec!["IMG-20230504-WA0001.jpg"]);

    // A rename keeps the mark with the photo.
    let renamed = h.photo("pics/kept.jpg");
    h.store.relocate(&mine, &renamed).expect("relocate");
    assert!(
        h.store
            .source_of(&renamed)
            .expect("store")
            .expect("row")
            .mine
    );
    assert_eq!(h.query(&messaging), vec!["IMG-20230504-WA0001.jpg"]);

    // Unmarking brings it back.
    assert_eq!(
        h.store
            .unmark_mine(std::slice::from_ref(&renamed))
            .expect("unmark"),
        1
    );
    assert_eq!(h.query(&messaging).len(), 2);

    // Deleting forgets the classification and the mark.
    h.store
        .mark_mine(std::slice::from_ref(&renamed))
        .expect("mark");
    h.store.forget(&renamed).expect("forget");
    assert!(h.store.source_of(&renamed).expect("store").is_none());
    let rows: i64 = h
        .store
        .connection()
        .query_row("SELECT COUNT(*) FROM photo_mine", [], |row| row.get(0))
        .expect("count");
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn a_mark_does_not_apply_once_the_photo_is_another_source() {
    let h = harness();
    h.write("pics/forward.jpg", &jpeg(1200, 800, &no_exif()), 1);
    h.run(&h.service(None)).await;
    let photo = h.photo("pics/forward.jpg");
    h.store
        .mark_mine(std::slice::from_ref(&photo))
        .expect("mark");
    // The photo is classified differently later (a new rule table, say): the mark was for the
    // old source only.
    h.store
        .set_source(
            &photo,
            &SourceVerdict {
                source: PhotoSource::Messaging,
                evidence: Vec::new(),
                rule_version: RULE_TABLE_VERSION,
                size_bytes: None,
                capture: PhotoCapture::default(),
            },
        )
        .expect("set");

    assert_eq!(h.query(&messaging_filter()), vec!["forward.jpg"]);
}

/// A JPEG with EXIF `DateTimeOriginal` 2024-03-05 14:07:09 and GPS 10°20'30" S, 5° E.
fn jpeg_with_time_and_gps(with_longitude: bool) -> Vec<u8> {
    let mut t = b"II*\0".to_vec();
    t.extend_from_slice(&8_u32.to_le_bytes());
    let entry = |t: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
        for part in [tag.to_le_bytes().as_slice(), &kind.to_le_bytes()] {
            t.extend_from_slice(part);
        }
        t.extend_from_slice(&count.to_le_bytes());
        t.extend_from_slice(&value.to_le_bytes());
    };
    // IFD0 at 8 (ends 38): Exif IFD pointer and GPS IFD pointer.
    t.extend_from_slice(&2_u16.to_le_bytes());
    entry(&mut t, 0x8769, 4, 1, 38);
    entry(&mut t, 0x8825, 4, 1, 76);
    t.extend_from_slice(&0_u32.to_le_bytes());
    // Exif IFD at 38 (ends 56): DateTimeOriginal at 56.
    t.extend_from_slice(&1_u16.to_le_bytes());
    entry(&mut t, 0x9003, 2, 20, 56);
    t.extend_from_slice(&0_u32.to_le_bytes());
    t.extend_from_slice(b"2024:03:05 14:07:09\0");
    // GPS IFD at 76 (ends 130): the longitude entries are left out when incomplete.
    let entries = if with_longitude { 4_u16 } else { 2 };
    t.extend_from_slice(&entries.to_le_bytes());
    entry(&mut t, 1, 2, 2, u32::from_le_bytes([b'S', 0, 0, 0]));
    entry(&mut t, 2, 5, 3, 76 + 2 + u32::from(entries) * 12 + 4);
    if with_longitude {
        entry(&mut t, 3, 2, 2, u32::from_le_bytes([b'E', 0, 0, 0]));
        entry(&mut t, 4, 5, 3, 76 + 2 + u32::from(entries) * 12 + 4 + 24);
    }
    t.extend_from_slice(&0_u32.to_le_bytes());
    for (numerator, denominator) in [(10_u32, 1_u32), (20, 1), (30, 1), (5, 1), (0, 1), (0, 1)]
        .into_iter()
        .take(if with_longitude { 6 } else { 3 })
    {
        t.extend_from_slice(&numerator.to_le_bytes());
        t.extend_from_slice(&denominator.to_le_bytes());
    }
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend_from_slice(&t);
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    jpeg.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
    jpeg.extend_from_slice(&app1);
    jpeg.extend_from_slice(&[0xFF, 0xD9]);
    jpeg
}

#[test]
fn the_capture_time_and_gps_come_from_the_exif_header_and_nothing_is_invented() {
    let capture = read_capture(&jpeg_with_time_and_gps(true));
    assert_eq!(capture.taken_at_ms, Some(1_709_647_629_000));
    let place = capture.place.expect("place");
    assert!((place.latitude + (10.0 + 20.0 / 60.0 + 30.0 / 3600.0)).abs() < 1e-9);
    assert!((place.longitude - 5.0).abs() < 1e-9);

    // Latitude without longitude is not a position.
    let partial = read_capture(&jpeg_with_time_and_gps(false));
    assert_eq!(partial.taken_at_ms, Some(1_709_647_629_000));
    assert_eq!(partial.place, None);

    assert_eq!(read_capture(b"not an image"), PhotoCapture::default());
    assert_eq!(read_capture(&png_bytes(4, 4)), PhotoCapture::default());
}

#[tokio::test]
async fn the_job_stores_the_exif_capture_time_and_falls_back_to_the_modification_time() {
    let h = harness();
    let dated = ExifBlock {
        main: Vec::new(),
        exif_ifd: vec![(0x9003, 2, 20, b"2024:03:05 14:07:09\0".to_vec())],
    };
    h.write("dated.jpg", &jpeg(64, 48, &dated), 7);
    h.write("plain.jpg", &jpeg(64, 48, &no_exif()), 7);
    h.run(&h.service(None)).await;

    assert_eq!(
        h.store.photo_time(&h.photo("dated.jpg")).unwrap(),
        Some(1_709_647_629_000)
    );
    assert_eq!(
        h.store.photo_time(&h.photo("plain.jpg")).unwrap(),
        Some(i64::try_from(T0_SECONDS + 7 * 60).unwrap() * 1_000)
    );
    assert_eq!(h.store.photo_place(&h.photo("dated.jpg")).unwrap(), None);
}
