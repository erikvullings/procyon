//! Tests of the caption stage (task 0426) with a fake model that counts its calls.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use fm_knowledge::llm_gateway::{GenerationProfile, KnowledgeLlm};
use fm_vfs_onedrive::fixture::GraphFixture;
use sendril_llm::{EndpointLocality, LlmChatGeneration, LlmProfileError};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::caption::{
    CAPTION_STAGE, CaptionError, CaptionRequest, CaptionStage, LlmCaptionModel, PhotoCaptionModel,
    VisionProfileSource, known_people,
};
use super::job::{
    PhotoAnnotationService, PhotoConsent, PhotoJobConfig, PhotoJobOptions, PhotoJobProgress,
    PhotoJobStatus,
};
use super::model::{FieldSource, PhotoChangeKey, PhotoRecord, Sourced};
use super::stage::{AnnotationStage, UnavailableReason};
use super::store::PhotoAnnotationStore;
use super::test_support::{SIDECAR_WITH_DESCRIPTION, jpeg_bytes, local, onedrive, registry};
use fm_domain::Location;
use fm_metadata::{FaceRegion, NormalizedBox, RegionKind};

const PROFILE: Uuid = Uuid::from_u128(7);
/// A photo is a solid colour whose red level is `identity * SHADE_STEP`, so the fake model can tell
/// which photo it was shown (the image is re-encoded and resized on the way).
const SHADE_STEP: u32 = 24;

fn shade_jpeg(identity: u32) -> Vec<u8> {
    let red = u8::try_from(identity * SHADE_STEP).expect("identity fits a colour channel");
    let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        64,
        48,
        image::Rgb([red, 90, 90]),
    ));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Jpeg)
        .expect("encode");
    bytes.into_inner()
}

/// What the fake model was asked.
#[derive(Debug, Clone)]
struct Call {
    user_prompt: String,
    system_prompt: String,
    width: u32,
    image_count: usize,
}

type Script = Arc<dyn Fn(u32) -> Result<String, LlmProfileError> + Send + Sync>;

struct FakeLlm {
    vision: bool,
    script: Script,
    delay: Duration,
    calls: Mutex<Vec<Call>>,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
}

fn good_reply(_: u32) -> Result<String, LlmProfileError> {
    Ok(
        r#"{"description": "Two dunes under a pink sky.", "tags": ["Dunes", "sky", "dunes"]}"#
            .to_owned(),
    )
}

impl FakeLlm {
    fn new(
        script: impl Fn(u32) -> Result<String, LlmProfileError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            vision: true,
            script: Arc::new(script),
            delay: Duration::ZERO,
            calls: Mutex::new(Vec::new()),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
        })
    }

    fn with(vision: bool, delay: Duration) -> Arc<Self> {
        Arc::new(Self {
            vision,
            script: Arc::new(good_reply),
            delay,
            calls: Mutex::new(Vec::new()),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().expect("lock").clone()
    }

    fn widths(&self) -> Vec<u32> {
        self.calls().iter().map(|call| call.width).collect()
    }
}

#[async_trait]
impl KnowledgeLlm for FakeLlm {
    fn generation_profile(&self, id: Uuid) -> Result<GenerationProfile, LlmProfileError> {
        Ok(GenerationProfile {
            id,
            name: "fake".to_owned(),
            model: "fake-vision".to_owned(),
            ollama: false,
            maximum_answer_tokens: None,
            temperature: 0.2,
            locality: EndpointLocality::Loopback,
            endpoint: "http://127.0.0.1:1".into(),
            redact_filenames: false,
        })
    }

    async fn summary_context_window(
        &self,
        _id: Uuid,
        _cancellation: &CancellationToken,
    ) -> Result<(u32, bool), LlmProfileError> {
        Err(LlmProfileError::InvalidConfiguration)
    }

    async fn supports_vision(&self, _id: Uuid, _cancellation: &CancellationToken) -> bool {
        self.vision
    }

    async fn generate(
        &self,
        _id: Uuid,
        generation: LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<String, LlmProfileError> {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
        let width = generation
            .images
            .first()
            .and_then(|image| image::load_from_memory(&image.data).ok())
            .map_or(0, |decoded| {
                let rgb = decoded.to_rgb8();
                let red = u32::from(rgb.get_pixel(rgb.width() / 2, rgb.height() / 2)[0]);
                (red + SHADE_STEP / 2) / SHADE_STEP
            });
        self.calls.lock().expect("lock").push(Call {
            user_prompt: generation.user_prompt.clone(),
            system_prompt: generation.system_prompt.clone(),
            width,
            image_count: generation.images.len(),
        });
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        (self.script)(width)
    }
}

struct Profile(Result<Uuid, UnavailableReason>);

impl VisionProfileSource for Profile {
    fn vision_profile(&self) -> Result<Uuid, UnavailableReason> {
        self.0.clone()
    }
}

fn model(llm: &Arc<FakeLlm>, profile: Result<Uuid, UnavailableReason>) -> LlmCaptionModel {
    LlmCaptionModel::new(
        Arc::clone(llm) as Arc<dyn KnowledgeLlm>,
        Arc::new(Profile(profile)),
        1,
    )
}

fn request() -> CaptionRequest {
    CaptionRequest {
        media_type: "image/jpeg".to_owned(),
        image: jpeg_bytes(32, 24),
        facet: None,
        people: Vec::new(),
    }
}

// --- the model: reply parsing, prompt, availability, limits -------------------------------------

#[tokio::test]
async fn a_reply_in_a_code_fence_is_cleaned_into_a_caption_with_unique_lowercase_tags() {
    let llm = FakeLlm::new(|_| {
        Ok("```json\n{\"description\": \"  A  dog\\non a beach. \", \"tags\": [\"Dog\", \"#beach\", \"dog\", \"\", \"Sea\"]}\n```".to_owned())
    });
    let reply = model(&llm, Ok(PROFILE))
        .caption(request(), &CancellationToken::new())
        .await
        .expect("caption");

    assert_eq!(reply.description, "A dog on a beach.");
    assert_eq!(reply.tags, ["dog", "beach", "sea"]);
}

#[tokio::test]
async fn a_reply_that_is_not_a_caption_is_a_failure_not_a_panic() {
    for text in [
        "I cannot help with that.",
        "{\"tags\": [\"a\"]}",
        "{\"description\": \"   \"}",
        "[1, 2]",
    ] {
        let reply = text.to_owned();
        let llm = FakeLlm::new(move |_| Ok(reply.clone()));
        let error = model(&llm, Ok(PROFILE))
            .caption(request(), &CancellationToken::new())
            .await
            .expect_err("not a caption");
        assert!(
            matches!(error, CaptionError::Failed(_)),
            "{text}: {error:?}"
        );
    }
}

#[tokio::test]
async fn the_prompt_carries_date_place_and_labelled_names_and_forbids_guessing_who_is_who() {
    let llm = FakeLlm::new(good_reply);
    let mut with_context = request();
    with_context.facet = Some(fm_vfs::PhotoFacet {
        taken_at: Some("2024-07-14T09:30:00Z".to_owned()),
        camera: Some("Canon EOS R6".to_owned()),
        latitude: Some(52.3702),
        longitude: Some(4.8952),
    });
    with_context.people = vec!["Anna".to_owned(), "Ben".to_owned()];
    let bare = request();
    let model = model(&llm, Ok(PROFILE));

    model
        .caption(with_context, &CancellationToken::new())
        .await
        .expect("caption");
    model
        .caption(bare, &CancellationToken::new())
        .await
        .expect("caption");

    let calls = llm.calls();
    assert_eq!(calls[0].image_count, 1);
    let prompt = &calls[0].user_prompt;
    assert!(prompt.contains("2024-07-14T09:30:00Z"), "{prompt}");
    assert!(prompt.contains("52.3702, 4.8952"), "{prompt}");
    assert!(prompt.contains("Anna, Ben"), "{prompt}");
    assert!(
        !calls[1].user_prompt.contains("Anna") && calls[1].user_prompt.contains("nothing is known"),
        "{}",
        calls[1].user_prompt
    );
    let system = &calls[0].system_prompt;
    assert!(system.contains("Never say who a person is"), "{system}");
    assert!(system.contains("JSON"), "{system}");
}

#[tokio::test]
async fn without_a_vision_model_or_consent_the_model_is_unavailable_and_nothing_is_sent() {
    let text_only = FakeLlm::with(false, Duration::ZERO);
    let no_vision = model(&text_only, Ok(PROFILE));
    assert_eq!(
        no_vision.ready(&CancellationToken::new()).await,
        Err(CaptionError::Unavailable(
            UnavailableReason::NeedsVisionModel
        ))
    );

    let llm = FakeLlm::new(good_reply);
    for reason in [
        UnavailableReason::RemoteModelNeedsConsent,
        UnavailableReason::NeedsVisionModel,
    ] {
        let unavailable = model(&llm, Err(reason.clone()));
        assert_eq!(
            unavailable.ready(&CancellationToken::new()).await,
            Err(CaptionError::Unavailable(reason.clone()))
        );
        assert_eq!(
            unavailable
                .caption(request(), &CancellationToken::new())
                .await,
            Err(CaptionError::Unavailable(reason))
        );
    }
    assert!(text_only.calls().is_empty() && llm.calls().is_empty());
}

#[tokio::test]
async fn an_endpoint_that_asks_for_consent_makes_the_model_unavailable() {
    let llm = FakeLlm::new(|_| {
        Err(LlmProfileError::ConsentRequired(
            "api.example.com".to_owned(),
        ))
    });
    let error = model(&llm, Ok(PROFILE))
        .caption(request(), &CancellationToken::new())
        .await
        .expect_err("consent");
    assert_eq!(
        error,
        CaptionError::Unavailable(UnavailableReason::RemoteModelNeedsConsent)
    );
}

#[tokio::test]
async fn calls_are_one_at_a_time_and_a_slow_call_times_out() {
    let llm = FakeLlm::with(true, Duration::from_millis(40));
    let shared = Arc::new(model(&llm, Ok(PROFILE)));
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let model = Arc::clone(&shared);
        tasks.push(tokio::spawn(async move {
            model.caption(request(), &CancellationToken::new()).await
        }));
    }
    for task in tasks {
        task.await.expect("join").expect("caption");
    }
    assert_eq!(llm.max_in_flight.load(Ordering::SeqCst), 1);

    let slow = FakeLlm::with(true, Duration::from_secs(5));
    let timed = model(&slow, Ok(PROFILE)).with_timeout(Duration::from_millis(30));
    let error = timed
        .caption(request(), &CancellationToken::new())
        .await
        .expect_err("timeout");
    assert!(matches!(error, CaptionError::Failed(_)), "{error:?}");
}

#[tokio::test]
async fn a_cancelled_call_stops_at_once() {
    let slow = FakeLlm::with(true, Duration::from_secs(5));
    let cancellation = CancellationToken::new();
    let canceller = cancellation.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        canceller.cancel();
    });

    let result = model(&slow, Ok(PROFILE))
        .caption(request(), &cancellation)
        .await;

    assert_eq!(result, Err(CaptionError::Cancelled));
}

#[test]
fn known_people_are_listed_names_and_labelled_faces_without_duplicates() {
    let face = |name: Option<&str>| Sourced {
        value: FaceRegion {
            name: name.map(str::to_owned),
            kind: RegionKind::Face,
            area: NormalizedBox {
                x: 0.5,
                y: 0.5,
                w: 0.1,
                h: 0.1,
            },
        },
        source: FieldSource::Xmp,
    };
    let record = PhotoRecord {
        location: onedrive("a.jpg"),
        change_key: PhotoChangeKey {
            photo: "k".to_owned(),
            sidecar: None,
        },
        description: None,
        tags: Vec::new(),
        hierarchical_tags: Vec::new(),
        persons: vec![Sourced {
            value: "Anna".to_owned(),
            source: FieldSource::Xmp,
        }],
        faces: vec![face(Some("Anna")), face(Some(" Ben ")), face(None)],
        rating: None,
        tag_origins: Vec::new(),
        description_origin: None,
    };

    assert_eq!(known_people(&record), ["Anna", "Ben"]);
}

// --- the stage in the job -------------------------------------------------------------------------

struct AllowAll;

impl PhotoConsent for AllowAll {
    fn allows(&self, _folder: &Location) -> bool {
        true
    }
}

struct Harness {
    dir: tempfile::TempDir,
    store: Arc<PhotoAnnotationStore>,
}

fn harness() -> Harness {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Arc::new(PhotoAnnotationStore::open(&dir.path().join("semantic")).expect("store"));
    Harness { dir, store }
}

impl Harness {
    fn album(&self) -> PathBuf {
        let album = self.dir.path().join("album");
        std::fs::create_dir_all(&album).expect("album");
        album
    }

    fn service(
        &self,
        fixture: Option<&GraphFixture>,
        llm: &Arc<FakeLlm>,
        profile: Result<Uuid, UnavailableReason>,
    ) -> PhotoAnnotationService {
        let stage: Arc<dyn AnnotationStage> =
            Arc::new(CaptionStage::new(Arc::new(model(llm, profile))));
        PhotoAnnotationService::new(
            Arc::new(registry(fixture)),
            Arc::clone(&self.store),
            Arc::new(AllowAll),
            vec![stage],
            PhotoJobConfig {
                concurrency: 2,
                read_embedded_xmp: false,
                deferred_concurrency: 1,
                temp_dir: self.dir.path().join("tmp"),
            },
        )
    }
}

fn captions() -> PhotoJobOptions {
    PhotoJobOptions { captions: true }
}

async fn run(
    service: &PhotoAnnotationService,
    root: &Location,
    options: PhotoJobOptions,
) -> PhotoJobProgress {
    let id = service.start_with(root.clone(), options).expect("start");
    for _ in 0..600 {
        let progress = service.progress(id).expect("progress");
        if progress.status != PhotoJobStatus::Running {
            return progress;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the job did not finish");
}

fn caption_runs(progress: &PhotoJobProgress) -> u64 {
    progress
        .stage_runs
        .iter()
        .find(|(id, _)| id == CAPTION_STAGE)
        .map_or(0, |(_, runs)| *runs)
}

fn write_photo(album: &Path, name: &str, shade: u32, age_days: u64) {
    let path = album.join(name);
    std::fs::write(&path, shade_jpeg(shade)).expect("photo");
    let modified = SystemTime::now() - Duration::from_secs(age_days * 86_400);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .expect("open")
        .set_modified(modified)
        .expect("mtime");
}

fn write_sidecar(album: &Path, photo: &str, body: &str) {
    let xml = format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:Iptc4xmpExt="http://iptc.org/std/Iptc4xmpExt/2008-02-29/" {body}</rdf:Description></rdf:RDF></x:xmpmeta>"#
    );
    std::fs::write(album.join(format!("{photo}.xmp")), xml).expect("sidecar");
}

#[tokio::test]
async fn only_a_photo_without_a_description_is_captioned_and_the_caption_is_generated() {
    let h = harness();
    let album = h.album();
    write_photo(&album, "plain.jpg", 1, 1);
    write_photo(&album, "described.jpg", 2, 1);
    std::fs::write(
        album.join("described.jpg.xmp"),
        SIDECAR_WITH_DESCRIPTION.as_bytes(),
    )
    .expect("sidecar");
    let llm = FakeLlm::new(good_reply);
    let service = h.service(None, &llm, Ok(PROFILE));

    let progress = run(&service, &local(&album), captions()).await;

    assert_eq!(progress.status, PhotoJobStatus::Completed);
    assert_eq!(progress.failed, 0);
    assert_eq!(
        llm.widths(),
        [1],
        "zero model calls for the XMP-described photo"
    );
    assert_eq!(caption_runs(&progress), 1);
    assert_eq!(progress.deferred_pending, 0);
    let plain = service
        .record(&local(&album.join("plain.jpg")))
        .expect("record")
        .expect("indexed");
    let description = plain.description.expect("caption");
    assert_eq!(description.value, "Two dunes under a pink sky.");
    assert_eq!(description.source, FieldSource::Generated);
    let tags: Vec<&str> = plain.tags.iter().map(|tag| tag.value.as_str()).collect();
    assert_eq!(tags, ["dunes", "sky"]);
    assert!(
        plain
            .tags
            .iter()
            .all(|tag| tag.source == FieldSource::Generated)
    );
    let described = service
        .record(&local(&album.join("described.jpg")))
        .expect("record")
        .expect("indexed");
    let description = described.description.expect("description");
    assert_eq!(description.value, "Dunes at dusk");
    assert_eq!(description.source, FieldSource::Xmp);
}

#[tokio::test]
async fn a_job_without_the_captions_option_hands_no_photo_to_the_model() {
    let h = harness();
    let album = h.album();
    write_photo(&album, "plain.jpg", 1, 1);
    let llm = FakeLlm::new(good_reply);
    let service = h.service(None, &llm, Ok(PROFILE));

    let progress = run(&service, &local(&album), PhotoJobOptions::default()).await;

    assert_eq!(progress.status, PhotoJobStatus::Completed);
    assert!(llm.calls().is_empty());
    let record = service
        .record(&local(&album.join("plain.jpg")))
        .expect("record")
        .expect("indexed");
    assert!(record.description.is_none());
}

#[tokio::test]
async fn favourites_come_first_then_the_newest() {
    let h = harness();
    let album = h.album();
    // (name, shade = identity, age in days, rating)
    let photos = [
        ("old-plain.jpg", 3_u32, 30_u64, None),
        ("new-plain.jpg", 4, 1, None),
        ("old-fav.jpg", 5, 400, Some(5)),
        ("new-fav.jpg", 6, 2, Some(4)),
        ("middle-three-stars.jpg", 7, 10, Some(3)),
    ];
    for (name, shade, age, rating) in photos {
        write_photo(&album, name, shade, age);
        if let Some(rating) = rating {
            write_sidecar(&album, name, &format!("xmp:Rating=\"{rating}\">"));
        }
    }
    let llm = FakeLlm::new(good_reply);
    let service = h.service(None, &llm, Ok(PROFILE));

    let progress = run(&service, &local(&album), captions()).await;

    assert_eq!(progress.failed, 0, "{progress:?}");
    // favourites (rating >= 4): newest first; then the rest, newest first.
    assert_eq!(llm.widths(), [6, 5, 4, 7, 3]);
}

#[tokio::test]
async fn named_people_from_xmp_reach_the_prompt() {
    let h = harness();
    let album = h.album();
    write_photo(&album, "party.jpg", 8, 1);
    write_sidecar(
        &album,
        "party.jpg",
        "><Iptc4xmpExt:PersonInImage><rdf:Bag><rdf:li>Anna</rdf:li></rdf:Bag></Iptc4xmpExt:PersonInImage>",
    );
    let llm = FakeLlm::new(good_reply);
    let service = h.service(None, &llm, Ok(PROFILE));

    run(&service, &local(&album), captions()).await;

    let calls = llm.calls();
    assert_eq!(calls.len(), 1);
    assert!(
        calls[0].user_prompt.contains("Anna"),
        "{}",
        calls[0].user_prompt
    );
}

#[tokio::test]
async fn a_remote_model_without_consent_gets_no_photo_and_the_stage_reports_why() {
    let h = harness();
    let album = h.album();
    write_photo(&album, "a.jpg", 1, 1);
    write_photo(&album, "b.jpg", 2, 1);
    let llm = FakeLlm::new(good_reply);
    let service = h.service(None, &llm, Err(UnavailableReason::RemoteModelNeedsConsent));

    let progress = run(&service, &local(&album), captions()).await;

    assert_eq!(progress.status, PhotoJobStatus::Completed);
    assert_eq!(progress.failed, 0);
    assert!(llm.calls().is_empty(), "no photo left the machine");
    assert_eq!(progress.unavailable_stages.len(), 1);
    assert_eq!(progress.unavailable_stages[0].stage, CAPTION_STAGE);
    assert_eq!(
        progress.unavailable_stages[0].reason,
        UnavailableReason::RemoteModelNeedsConsent
    );
}

#[tokio::test]
async fn a_model_without_vision_makes_the_stage_unavailable_and_other_stages_still_ran() {
    let h = harness();
    let album = h.album();
    write_photo(&album, "a.jpg", 1, 1);
    std::fs::write(album.join("a.jpg.xmp"), SIDECAR_WITH_DESCRIPTION.as_bytes()).expect("sidecar");
    write_photo(&album, "b.jpg", 2, 1);
    let llm = FakeLlm::with(false, Duration::ZERO);
    let service = h.service(None, &llm, Ok(PROFILE));

    let progress = run(&service, &local(&album), captions()).await;

    assert!(llm.calls().is_empty());
    assert_eq!(
        progress.unavailable_stages[0].reason,
        UnavailableReason::NeedsVisionModel
    );
    assert_eq!(progress.xmp_imported, 1);
    assert_eq!(progress.failed, 0);
}

#[tokio::test]
async fn an_unreadable_reply_is_a_recorded_failure_and_the_photo_is_retried_next_run() {
    let h = harness();
    let album = h.album();
    write_photo(&album, "good.jpg", 1, 2);
    write_photo(&album, "bad.jpg", 2, 1);
    let llm = FakeLlm::new(|width| {
        if width == 2 {
            Ok("sorry, no JSON".to_owned())
        } else {
            good_reply(width)
        }
    });
    let service = h.service(None, &llm, Ok(PROFILE));

    let first = run(&service, &local(&album), captions()).await;

    assert_eq!(first.failed, 1);
    assert_eq!(caption_runs(&first), 1);
    let bad = service
        .record(&local(&album.join("bad.jpg")))
        .expect("record")
        .expect("indexed");
    assert!(bad.description.is_none(), "no caption was invented");

    // The next run asks again for the failed photo only.
    let again = FakeLlm::new(good_reply);
    let service = h.service(None, &again, Ok(PROFILE));
    let second = run(&service, &local(&album), captions()).await;

    assert_eq!(again.widths(), [2]);
    assert_eq!(second.failed, 0);
}

#[tokio::test]
async fn captions_are_separately_resumable_after_a_run_without_them() {
    let h = harness();
    let album = h.album();
    write_photo(&album, "a.jpg", 1, 1);
    write_photo(&album, "b.jpg", 2, 2);
    let first_llm = FakeLlm::new(good_reply);
    let service = h.service(None, &first_llm, Ok(PROFILE));
    run(&service, &local(&album), PhotoJobOptions::default()).await;
    assert!(first_llm.calls().is_empty());

    let llm = FakeLlm::new(good_reply);
    let service = h.service(None, &llm, Ok(PROFILE));
    let progress = run(&service, &local(&album), captions()).await;
    let third = run(&service, &local(&album), captions()).await;

    assert_eq!(caption_runs(&progress), 2);
    assert_eq!(llm.widths(), [1, 2]);
    assert_eq!(
        caption_runs(&third),
        0,
        "a finished caption is not made again"
    );
    assert_eq!(llm.calls().len(), 2);
}

#[tokio::test]
async fn on_onedrive_an_unchanged_library_still_gets_its_missing_captions_and_the_facet_reaches_the_prompt()
 {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "beach.jpg", &shade_jpeg(9)).await;
    fixture.create_file("", "other.jpg", &shade_jpeg(10)).await;
    assert!(
        fixture
            .set_photo_facet(
                "beach.jpg",
                Some("2024-07-14T09:30:00Z"),
                Some((52.37, 4.89))
            )
            .await
    );
    let h = harness();
    let root = onedrive("");
    let quiet = FakeLlm::new(good_reply);
    let service = h.service(Some(&fixture), &quiet, Ok(PROFILE));
    // First run without captions: a baseline of the change feed is saved.
    run(&service, &root, PhotoJobOptions::default()).await;
    assert!(quiet.calls().is_empty());

    let llm = FakeLlm::new(good_reply);
    let service = h.service(Some(&fixture), &llm, Ok(PROFILE));
    // Nothing changed online, so the change feed lists no folder; the captions still owed come
    // from the index.
    let progress = run(&service, &root, captions()).await;

    assert_eq!(caption_runs(&progress), 2, "{progress:?}");
    let calls = llm.calls();
    let beach = calls.iter().find(|call| call.width == 9).expect("beach");
    assert!(
        beach.user_prompt.contains("2024-07-14T09:30:00Z"),
        "{}",
        beach.user_prompt
    );
    assert!(
        beach.user_prompt.contains("52.3700, 4.8900"),
        "{}",
        beach.user_prompt
    );
    let other = calls.iter().find(|call| call.width == 10).expect("other");
    assert!(
        other.user_prompt.contains("nothing is known"),
        "{}",
        other.user_prompt
    );
}

#[test]
fn the_caption_stage_is_deferred_and_needed_only_without_a_description() {
    let stage = CaptionStage::new(Arc::new(model(&FakeLlm::new(good_reply), Ok(PROFILE))));
    let mut record = PhotoRecord {
        location: onedrive("a.jpg"),
        change_key: PhotoChangeKey {
            photo: "k".to_owned(),
            sidecar: None,
        },
        description: None,
        tags: Vec::new(),
        hierarchical_tags: Vec::new(),
        persons: Vec::new(),
        faces: Vec::new(),
        rating: None,
        tag_origins: Vec::new(),
        description_origin: None,
    };

    assert!(stage.deferred());
    assert!(stage.is_needed(&record));
    record.description = Some(Sourced {
        value: "x".to_owned(),
        source: FieldSource::Generated,
    });
    assert!(!stage.is_needed(&record));
}

// --- searching captions --------------------------------------------------------------------------

#[tokio::test]
async fn captions_and_keywords_are_found_by_every_word_case_insensitively() {
    let h = harness();
    let album = h.album();
    write_photo(&album, "dune.jpg", 1, 1);
    write_photo(&album, "city.jpg", 2, 2);
    let llm = FakeLlm::new(|shade| {
        Ok(if shade == 1 {
            r#"{"description": "Two dunes under a pink sky.", "tags": ["beach"]}"#
        } else {
            r#"{"description": "A tram in the city.", "tags": ["tram"]}"#
        }
        .to_owned())
    });
    let service = h.service(None, &llm, Ok(PROFILE));
    run(&service, &local(&album), captions()).await;
    let names = |query: &str| -> Vec<String> {
        h.store
            .search_annotations(query, 10)
            .expect("search")
            .into_iter()
            .map(|(location, _)| {
                location
                    .uri
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    };

    assert_eq!(names("PINK dunes"), ["dune.jpg"]);
    assert_eq!(names("tram"), ["city.jpg"]);
    assert_eq!(
        names("pink tram"),
        Vec::<String>::new(),
        "every word must match"
    );
    assert_eq!(names("  "), Vec::<String>::new());
    assert_eq!(names("beach"), ["dune.jpg"], "keywords are searched too");
}

#[test]
fn fusing_keeps_photos_found_both_ways_first_and_counts_each_photo_once() {
    use super::vectors::{PhotoSearchHit, fuse_photo_hits};
    let hit = |name: &str| PhotoSearchHit {
        location: onedrive(name),
        score: 0.0,
    };

    let fused = fuse_photo_hits(
        vec![
            vec![hit("a.jpg"), hit("b.jpg")],
            vec![hit("c.jpg"), hit("b.jpg")],
        ],
        3,
    );

    let names: Vec<&str> = fused
        .iter()
        .map(|hit| hit.location.uri.rsplit('/').next().unwrap_or_default())
        .collect();
    assert_eq!(names, ["b.jpg", "a.jpg", "c.jpg"]);

    // Three interleaved lists: b.jpg is in all three, d.jpg leads two, a.jpg and c.jpg one.
    let fused = fuse_photo_hits(
        vec![
            vec![hit("a.jpg"), hit("b.jpg")],
            vec![hit("d.jpg"), hit("b.jpg"), hit("c.jpg")],
            vec![hit("d.jpg"), hit("b.jpg")],
        ],
        4,
    );
    let names: Vec<&str> = fused
        .iter()
        .map(|hit| hit.location.uri.rsplit('/').next().unwrap_or_default())
        .collect();
    assert_eq!(names, ["b.jpg", "d.jpg", "a.jpg", "c.jpg"]);
}
