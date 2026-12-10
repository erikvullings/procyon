//! Tests of zero-shot tags, caption reuse and caption priority (task 0433) with the fake semantic
//! capability, whose "image" and label embeddings share a small bag-of-words space.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use fm_domain::Location;
use fm_knowledge::semantic::{
    FakePhotoLabeler, FakeSemanticCapability, LibraryId, SemanticCapability, SemanticScope,
    SemanticService, TenantId,
};
use fm_settings::{PhotoLabelGroup, PhotoLabelSetting, PhotoTagSettings};
use tokio_util::sync::CancellationToken;

use super::caption::{
    CAPTION_STAGE, CaptionError, CaptionReply, CaptionRequest, CaptionStage, PhotoCaptionModel,
};
use super::job::{
    PhotoAnnotationService, PhotoConsent, PhotoJobConfig, PhotoJobOptions, PhotoJobProgress,
    PhotoJobStatus,
};
use super::model::GenerationMethod;
use super::stage::{AnnotationStage, UnavailableReason};
use super::store::{PhotoAnnotationStore, vector_id};
use super::tags::{
    CAPTION_REUSE_STAGE, CaptionReuseStage, FixedTagSettings, PhotoTagSettingsSource, TAG_STAGE,
    TagStage,
};
use super::test_support::{local, registry};
use super::vectors::{
    ImageEmbeddingStage, PhotoVectorBackend, PhotoVectorService, SemanticPhotoVectors,
};

const T0_SECONDS: u64 = 1_700_000_000;

/// Solid colours the fake labeler turns into the words of its embedding space.
#[derive(Clone, Copy)]
enum Subject {
    Beach,
    Dog,
    Cat,
    Car,
}

impl Subject {
    const fn pixel(self) -> [u8; 3] {
        match self {
            Self::Beach => [230, 10, 10],
            Self::Dog => [10, 230, 10],
            Self::Cat => [10, 10, 230],
            Self::Car => [128, 128, 128],
        }
    }
}

fn subject_jpeg(subject: Subject) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        64,
        64,
        image::Rgb(subject.pixel()),
    ))
    .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
    .expect("encode");
    bytes
}

fn labeler() -> FakePhotoLabeler {
    Arc::new(|bytes: &[u8]| {
        let pixel = image::load_from_memory(bytes)
            .map(|decoded| *decoded.to_rgb8().get_pixel(32, 32))
            .unwrap_or(image::Rgb([0, 0, 0]));
        let [r, g, b] = pixel.0;
        if r > 180 && g < 80 {
            "beach"
        } else if g > 180 && r < 80 {
            "dog"
        } else if b > 180 && r < 80 {
            "cat"
        } else {
            "car"
        }
        .to_owned()
    })
}

struct AllowAll;

impl PhotoConsent for AllowAll {
    fn allows(&self, _folder: &Location) -> bool {
        true
    }
}

/// A caption model that counts its calls and numbers its captions in call order.
#[derive(Default)]
struct CountingModel {
    calls: AtomicUsize,
    order: Mutex<Vec<String>>,
}

#[async_trait]
impl PhotoCaptionModel for CountingModel {
    async fn ready(&self, _cancellation: &CancellationToken) -> Result<(), CaptionError> {
        Ok(())
    }

    async fn caption(
        &self,
        _request: CaptionRequest,
        _cancellation: &CancellationToken,
    ) -> Result<CaptionReply, CaptionError> {
        let number = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let description = format!("model caption {number}");
        self.order.lock().expect("order").push(description.clone());
        Ok(CaptionReply {
            description,
            tags: Vec::new(),
        })
    }
}

struct Harness {
    dir: tempfile::TempDir,
    store: Arc<PhotoAnnotationStore>,
    fake: Arc<FakeSemanticCapability>,
    backend: Arc<SemanticPhotoVectors>,
    settings: Arc<FixedTagSettings>,
    model: Arc<CountingModel>,
}

fn harness(gemma: bool) -> Harness {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut fake = FakeSemanticCapability::new();
    if gemma {
        fake = fake.with_photo_vectors(labeler());
    }
    let fake = Arc::new(fake);
    let semantic = SemanticService::new(Arc::clone(&fake) as Arc<dyn SemanticCapability>);
    let backend = Arc::new(SemanticPhotoVectors::new(
        semantic,
        SemanticScope::new(TenantId::new("device-local"), LibraryId::new("library")),
    ));
    Harness {
        store: Arc::new(PhotoAnnotationStore::open(&dir.path().join("semantic")).expect("store")),
        dir,
        fake,
        backend,
        settings: Arc::new(FixedTagSettings::default()),
        model: Arc::new(CountingModel::default()),
    }
}

impl Harness {
    fn album(&self) -> PathBuf {
        let album = self.dir.path().join("album");
        std::fs::create_dir_all(&album).expect("album");
        album
    }

    fn backend(&self) -> Arc<dyn PhotoVectorBackend> {
        Arc::clone(&self.backend) as Arc<dyn PhotoVectorBackend>
    }

    fn service(&self) -> PhotoAnnotationService {
        let settings = Arc::clone(&self.settings) as Arc<dyn PhotoTagSettingsSource>;
        let stages: Vec<Arc<dyn AnnotationStage>> = vec![
            Arc::new(ImageEmbeddingStage::new(
                Arc::clone(&self.store),
                self.backend(),
            )),
            Arc::new(TagStage::new(
                Arc::clone(&self.store),
                self.backend(),
                Arc::clone(&settings),
            )),
            Arc::new(CaptionReuseStage::new(
                Arc::clone(&self.store),
                self.backend(),
                settings,
            )),
            Arc::new(CaptionStage::new(
                Arc::clone(&self.model) as Arc<dyn PhotoCaptionModel>
            )),
        ];
        let vectors = Arc::new(PhotoVectorService::new(
            Arc::clone(&self.store),
            self.backend(),
            Arc::new(AllowAll),
        ));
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
        .with_vectors(vectors)
    }

    async fn run(&self, service: &PhotoAnnotationService, captions: bool) -> PhotoJobProgress {
        let id = service
            .start_with(local(&self.album()), PhotoJobOptions { captions })
            .expect("start");
        for _ in 0..800 {
            let progress = service.progress(id).expect("progress");
            if progress.status != PhotoJobStatus::Running {
                return progress;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the job did not finish");
    }

    fn record(&self, name: &str) -> super::model::PhotoRecord {
        self.store
            .record(&local(&self.album().join(name)))
            .expect("store")
            .expect("indexed")
    }
}

/// Writes a photo of `subject` whose modification time is `minutes` after a fixed start.
fn write_photo(album: &Path, name: &str, subject: Subject, minutes: u64) {
    let path = album.join(name);
    std::fs::write(&path, subject_jpeg(subject)).expect("photo");
    std::fs::File::options()
        .write(true)
        .open(&path)
        .expect("open")
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(T0_SECONDS + minutes * 60))
        .expect("mtime");
}

fn write_sidecar(album: &Path, photo: &str, body: &str) {
    let xml = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/">{body}</rdf:Description></rdf:RDF></x:xmpmeta>"#
    );
    std::fs::write(album.join(format!("{photo}.xmp")), xml).expect("sidecar");
}

fn settings_with_window(minutes: u32, labels: Vec<PhotoLabelSetting>) -> PhotoTagSettings {
    PhotoTagSettings {
        labels,
        caption_reuse_window_minutes: minutes,
    }
}

fn tag_names(record: &super::model::PhotoRecord) -> Vec<String> {
    record.tags.iter().map(|tag| tag.value.clone()).collect()
}

#[tokio::test]
async fn a_gemma_library_tags_each_photo_with_the_labels_it_is_close_to_with_method_and_score() {
    let h = harness(true);
    write_photo(&h.album(), "shore.jpg", Subject::Beach, 0);
    write_photo(&h.album(), "puppy.jpg", Subject::Dog, 1);

    let progress = h.run(&h.service(), false).await;

    assert_eq!(progress.failed, 0, "{progress:?}");
    let shore = h.record("shore.jpg");
    assert_eq!(tag_names(&shore), ["beach"]);
    assert_eq!(shore.tag_origins.len(), 1);
    assert_eq!(shore.tag_origins[0].method, GenerationMethod::ZeroShot);
    assert!(shore.tag_origins[0].score.expect("score") > 0.99);
    assert_eq!(tag_names(&h.record("puppy.jpg")), ["dog"]);
    assert!(
        progress
            .stage_runs
            .iter()
            .any(|(stage, runs)| stage == TAG_STAGE && *runs == 2)
    );
}

#[tokio::test]
async fn xmp_tags_are_kept_never_duplicated_and_generated_tags_sit_beside_them() {
    let h = harness(true);
    write_photo(&h.album(), "shore.jpg", Subject::Beach, 0);
    write_sidecar(
        &h.album(),
        "shore.jpg",
        "<dc:subject><rdf:Bag><rdf:li>Beach</rdf:li><rdf:li>holiday</rdf:li></rdf:Bag></dc:subject>",
    );
    h.settings.set(settings_with_window(
        60,
        vec![PhotoLabelSetting {
            text: "beach house".to_owned(),
            group: PhotoLabelGroup::Scene,
        }],
    ));

    h.run(&h.service(), false).await;

    let shore = h.record("shore.jpg");
    let xmp: Vec<&str> = shore
        .tags
        .iter()
        .filter(|tag| tag.source == super::model::FieldSource::Xmp)
        .map(|tag| tag.value.as_str())
        .collect();
    assert_eq!(xmp.len(), 2, "both XMP tags remain: {xmp:?}");
    assert!(xmp.contains(&"Beach") && xmp.contains(&"holiday"));
    let generated: Vec<&str> = shore
        .tags
        .iter()
        .filter(|tag| tag.source == super::model::FieldSource::Generated)
        .map(|tag| tag.value.as_str())
        .collect();
    assert_eq!(
        generated,
        ["beach house"],
        "'beach' already exists from XMP"
    );
}

#[tokio::test]
async fn an_e5_library_reports_the_tag_stage_unavailable_with_the_existing_reason_and_tags_nothing()
{
    let h = harness(false);
    write_photo(&h.album(), "shore.jpg", Subject::Beach, 0);

    let progress = h.run(&h.service(), false).await;

    assert_eq!(progress.failed, 0, "{progress:?}");
    for stage in ["image-embedding", TAG_STAGE] {
        let reported = progress
            .unavailable_stages
            .iter()
            .find(|unavailable| unavailable.stage == stage)
            .unwrap_or_else(|| panic!("{stage} unavailable: {progress:?}"));
        assert_eq!(reported.reason, UnavailableReason::NeedsGemmaImageLibrary);
    }
    assert!(h.record("shore.jpg").tags.is_empty());
    assert_eq!(h.fake.photo_embed_calls(), 0);
}

#[tokio::test]
async fn a_changed_vocabulary_tags_the_library_again_and_an_unchanged_one_does_not() {
    let h = harness(true);
    write_photo(&h.album(), "shore.jpg", Subject::Beach, 0);
    let service = h.service();
    h.run(&service, false).await;
    assert_eq!(tag_names(&h.record("shore.jpg")), ["beach"]);

    let unchanged = h.run(&service, false).await;
    assert_eq!(
        unchanged
            .stage_runs
            .iter()
            .find(|(stage, _)| stage == TAG_STAGE)
            .map_or(0, |(_, runs)| *runs),
        0,
        "nothing to redo"
    );

    h.settings.set(settings_with_window(
        60,
        vec![PhotoLabelSetting {
            text: "beach holiday".to_owned(),
            group: PhotoLabelGroup::Event,
        }],
    ));
    h.run(&service, false).await;

    assert_eq!(
        tag_names(&h.record("shore.jpg")),
        ["beach", "beach holiday"]
    );
}

#[tokio::test]
async fn interleaved_bursts_with_unsorted_dates_share_one_caption_each_and_an_xmp_description_is_the_source_of_its_burst()
 {
    let h = harness(true);
    let album = h.album();
    // Four bursts; file names and times are interleaved and not in order.
    let photos = [
        ("img-07.jpg", Subject::Beach, 4),
        ("img-02.jpg", Subject::Dog, 5),
        ("img-11.jpg", Subject::Beach, 0),
        ("img-05.jpg", Subject::Cat, 10),
        ("img-01.jpg", Subject::Dog, 1),
        ("img-09.jpg", Subject::Car, 7),
        ("img-03.jpg", Subject::Beach, 2),
        ("img-12.jpg", Subject::Cat, 8),
        ("img-04.jpg", Subject::Car, 6),
        ("img-10.jpg", Subject::Dog, 3),
        ("img-06.jpg", Subject::Cat, 6),
        ("img-08.jpg", Subject::Car, 9),
    ];
    for (name, subject, minute) in photos {
        write_photo(&album, name, subject, minute);
    }
    write_sidecar(
        &album,
        "img-09.jpg",
        "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Our old car</rdf:li></rdf:Alt></dc:description>",
    );

    let progress = h.run(&h.service(), true).await;

    assert_eq!(progress.failed, 0, "{progress:?}");
    // Beach, dog and cat bursts: one model call each. The car burst has an XMP description.
    assert_eq!(h.model.calls.load(Ordering::SeqCst), 3);
    let burst = |subject: Subject| -> Vec<&str> {
        photos
            .iter()
            .filter(|(_, s, _)| s.pixel() == subject.pixel())
            .map(|(name, _, _)| *name)
            .collect()
    };
    for subject in [Subject::Beach, Subject::Dog, Subject::Cat, Subject::Car] {
        let names = burst(subject);
        let records: Vec<_> = names.iter().map(|name| h.record(name)).collect();
        let reused: Vec<_> = records
            .iter()
            .filter(|record| {
                record
                    .description_origin
                    .as_ref()
                    .is_some_and(|origin| origin.method == GenerationMethod::Reused)
            })
            .collect();
        assert_eq!(reused.len(), 2, "two of three reuse in {names:?}");
        for record in reused {
            let origin = record.description_origin.as_ref().expect("origin");
            let from = origin.from.as_ref().expect("source photo");
            let source = names
                .iter()
                .map(|name| h.record(name))
                .find(|candidate| candidate.location == *from)
                .expect("the source is in the same burst");
            assert_eq!(
                record.description.as_ref().map(|d| &d.value),
                source.description.as_ref().map(|d| &d.value)
            );
            assert_eq!(
                record.description.as_ref().expect("description").source,
                super::model::FieldSource::Generated
            );
        }
    }
    let described = h.record("img-09.jpg");
    assert_eq!(described.description.expect("xmp").value, "Our old car");
    assert!(described.description_origin.is_none());
    assert!(
        progress
            .stage_runs
            .iter()
            .any(|(stage, runs)| stage == CAPTION_REUSE_STAGE && *runs == 12 - 1)
    );
}

#[tokio::test]
async fn a_reused_caption_is_never_the_source_of_another_reuse() {
    let h = harness(true);
    let album = h.album();
    // Same burst look; 0 and 20 and 40 minutes with a 30 minute window.
    write_photo(&album, "a.jpg", Subject::Beach, 0);
    write_photo(&album, "b.jpg", Subject::Beach, 20);
    write_photo(&album, "c.jpg", Subject::Beach, 40);
    h.settings.set(settings_with_window(30, Vec::new()));

    h.run(&h.service(), true).await;

    // Newest first: c is captioned by the model, b reuses c, a is out of c's window and may not
    // chain through b, so it gets its own model caption.
    assert_eq!(h.model.calls.load(Ordering::SeqCst), 2);
    let (a, b, c) = (h.record("a.jpg"), h.record("b.jpg"), h.record("c.jpg"));
    assert!(c.description_origin.is_none() && c.description.is_some());
    assert_eq!(
        b.description_origin.as_ref().and_then(|o| o.from.clone()),
        Some(c.location.clone())
    );
    assert!(a.description_origin.is_none(), "a has a real caption");
    assert_ne!(a.description, b.description);
}

#[tokio::test]
async fn a_zero_window_turns_reuse_off_and_every_photo_is_captioned_by_the_model() {
    let h = harness(true);
    let album = h.album();
    write_photo(&album, "a.jpg", Subject::Beach, 0);
    write_photo(&album, "b.jpg", Subject::Beach, 1);
    h.settings.set(settings_with_window(0, Vec::new()));

    h.run(&h.service(), true).await;

    assert_eq!(h.model.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_e5_library_reports_reuse_unavailable_while_the_caption_model_still_runs() {
    let h = harness(false);
    write_photo(&h.album(), "a.jpg", Subject::Beach, 0);

    let progress = h.run(&h.service(), true).await;

    assert_eq!(progress.failed, 0, "{progress:?}");
    assert!(progress.unavailable_stages.iter().any(|stage| {
        stage.stage == CAPTION_REUSE_STAGE
            && stage.reason == UnavailableReason::NeedsGemmaImageLibrary
    }));
    assert_eq!(h.model.calls.load(Ordering::SeqCst), 1);
    assert!(h.record("a.jpg").description.is_some());
}

#[tokio::test]
async fn a_reused_caption_is_replaced_by_a_real_one_on_request_and_never_reused_again() {
    let h = harness(true);
    let album = h.album();
    write_photo(&album, "a.jpg", Subject::Beach, 0);
    write_photo(&album, "b.jpg", Subject::Beach, 1);
    let service = h.service();
    h.run(&service, true).await;
    assert_eq!(h.model.calls.load(Ordering::SeqCst), 1);
    let reused = ["a.jpg", "b.jpg"]
        .into_iter()
        .find(|name| h.record(name).description_origin.is_some())
        .expect("one photo reused");
    let location = local(&album.join(reused));

    let reset = h
        .store
        .reset_reused_captions(std::slice::from_ref(&location), CAPTION_STAGE)
        .expect("reset");
    assert_eq!(reset, 1);
    assert!(h.record(reused).description.is_none());
    // A photo that already has a real caption is left alone.
    let real = if reused == "a.jpg" { "b.jpg" } else { "a.jpg" };
    assert_eq!(
        h.store
            .reset_reused_captions(&[local(&album.join(real))], CAPTION_STAGE)
            .expect("noop"),
        0
    );
    h.run(&service, true).await;

    assert_eq!(
        h.model.calls.load(Ordering::SeqCst),
        2,
        "a real caption was made"
    );
    let again = h.record(reused);
    assert!(again.description.is_some());
    assert!(again.description_origin.is_none(), "not reused again");
}

#[tokio::test]
async fn favourites_and_photos_of_interest_come_first_then_unique_photos_then_near_duplicates() {
    let h = harness(true);
    let album = h.album();
    h.settings.set(settings_with_window(0, Vec::new()));
    // (name, subject, minute): newer = larger minute.
    for (name, subject, minute) in [
        ("fav.jpg", Subject::Beach, 5),
        ("dup-new.jpg", Subject::Beach, 9),
        ("dup-old.jpg", Subject::Beach, 1),
        ("solo.jpg", Subject::Car, 2),
        ("looked-at.jpg", Subject::Dog, 3),
        ("dog-twin-new.jpg", Subject::Dog, 8),
    ] {
        write_photo(&album, name, subject, minute);
    }
    write_sidecar(&album, "fav.jpg", "<xmp:Rating>5</xmp:Rating>");
    let service = h.service();
    // Walk without captions first, so the index knows the photos; then the person opens one.
    h.run(&service, false).await;
    h.store
        .mark_interest(&[local(&album.join("looked-at.jpg"))], 1)
        .expect("interest");

    h.run(&service, true).await;

    let order = [
        "fav.jpg",
        "looked-at.jpg",
        "solo.jpg",
        "dup-new.jpg",
        "dog-twin-new.jpg",
        "dup-old.jpg",
    ];
    let mut numbered: Vec<(usize, &str)> = order
        .iter()
        .map(|name| {
            let caption = h.record(name).description.expect("captioned").value;
            let number: usize = caption
                .rsplit(' ')
                .next()
                .expect("n")
                .parse()
                .expect("number");
            (number, *name)
        })
        .collect();
    numbered.sort();
    assert_eq!(
        numbered.iter().map(|(_, name)| *name).collect::<Vec<_>>(),
        // wanted (newest first: fav at 5, looked-at at 3), unique, then duplicates newest first
        order
    );
}

#[tokio::test]
async fn label_scores_of_a_photo_are_available_by_group_for_the_source_filter() {
    let h = harness(true);
    write_photo(&h.album(), "a.jpg", Subject::Beach, 0);
    h.run(&h.service(), false).await;
    let vectors = PhotoVectorService::new(Arc::clone(&h.store), h.backend(), Arc::new(AllowAll));
    let photo = local(&h.album().join("a.jpg"));
    assert!(
        h.store
            .vector_is_mapped(&vector_id(&photo))
            .expect("mapped")
    );

    let rows = vectors
        .label_scores(
            &photo,
            super::labels::LabelVocabulary::builtin(),
            &[PhotoLabelGroup::Messaging, PhotoLabelGroup::Screenshot],
        )
        .await
        .expect("scores");

    assert!(rows.iter().any(|row| row.text == "meme with text"));
    assert!(
        rows.iter()
            .any(|row| row.text == "screenshot of a phone screen")
    );
    assert!(rows.iter().all(|row| matches!(
        row.group,
        PhotoLabelGroup::Messaging | PhotoLabelGroup::Screenshot
    )));
}
