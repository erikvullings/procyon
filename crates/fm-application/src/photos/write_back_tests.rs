//! Tests of the photo annotation write-back (task 0428): candidates, the preview, and the
//! operation on temp roots and the fake Graph server.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::Location;
use fm_metadata::{FaceRegion, NormalizedBox, RegionKind, parse_xmp};
use fm_operations::{
    ConflictPolicy, ExecutionOutcome, Operation, OperationExecutor, OperationKind,
    OperationProgressReporter, PauseToken, UndoAction,
};
use fm_transport_dto::{
    PhotoSidecarNamingDto, PhotoWriteBackFieldKindDto, PhotoWriteBackOptionsDto,
    PhotoWriteBackRefusalDto, PhotoWriteBackRequestDto, PhotoWriteBackStatusDto,
    PhotoWriteBackTargetDto, PhotoWriteBackWarningDto, StartOperationRequestDto,
};
use fm_vfs::ProviderRegistry;
use fm_vfs_onedrive::fixture::GraphFixture;
use tokio_util::sync::CancellationToken;

use super::faces::{FaceBounds, NewFace};
use super::follow::apply_changes;
use super::job::list_folder;
use super::model::{
    DescriptionOrigin, FieldSource, GeneratedFields, GenerationMethod, PhotoChangeKey, PhotoField,
    PhotoRecord, Sourced, TagOrigin,
};
use super::scan::match_photos;
use super::store::PhotoAnnotationStore;
use super::test_support::{jpeg_bytes, local, onedrive, registry};
use super::write_back::{Planned, WriteBackPlanner, candidate};
use super::write_back_executor::plan_write_back;
use crate::operations::file_changes::{FileChange, FileChangeHub, FileChangeSink};

const LIGHTROOM_TAGS: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    crs:Exposure2012="+0.35">
   <dc:subject><rdf:Bag><rdf:li>holiday</rdf:li></rdf:Bag></dc:subject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

fn options(target: PhotoWriteBackTargetDto) -> PhotoWriteBackOptionsDto {
    PhotoWriteBackOptionsDto {
        target,
        include_generated_tags: true,
        min_tag_score: None,
        sidecar_naming: PhotoSidecarNamingDto::PhotoNameXmp,
        keep_backup: None,
        accept_embedded_warning: true,
    }
}

fn request(photos: &[&Location], options: PhotoWriteBackOptionsDto) -> PhotoWriteBackRequestDto {
    PhotoWriteBackRequestDto {
        photos: photos.iter().map(|photo| (*photo).clone().into()).collect(),
        options,
    }
}

struct Collect(Mutex<Vec<FileChange>>);

#[async_trait]
impl FileChangeSink for Collect {
    async fn apply(&self, changes: &[FileChange]) {
        self.0.lock().unwrap().extend_from_slice(changes);
    }
}

struct Bytes;

impl OperationProgressReporter for Bytes {
    fn report_bytes(&self, _additional_bytes: u64) {}
}

struct Harness {
    dir: tempfile::TempDir,
    store: Arc<PhotoAnnotationStore>,
    providers: ProviderRegistry,
    hub: Arc<FileChangeHub>,
    changes: Arc<Collect>,
}

impl Harness {
    fn new(fixture: Option<&GraphFixture>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(PhotoAnnotationStore::open(&dir.path().join("data")).unwrap());
        std::fs::create_dir_all(dir.path().join("album")).unwrap();
        let hub = Arc::new(FileChangeHub::default());
        let changes = Arc::new(Collect(Mutex::new(Vec::new())));
        hub.register("test", changes.clone());
        Self {
            dir,
            store,
            providers: registry(fixture),
            hub,
            changes,
        }
    }

    fn planner(&self) -> WriteBackPlanner {
        WriteBackPlanner {
            providers: Arc::new(self.providers.clone()),
            store: Arc::clone(&self.store),
        }
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join("album").join(name)
    }

    /// A photo file on disk, indexed with a generated caption and tags.
    fn photo(&self, name: &str, content: &[u8]) -> Location {
        std::fs::write(self.path(name), content).unwrap();
        let location = local(&self.path(name));
        self.index(&location);
        location
    }

    fn index(&self, location: &Location) {
        let folder = location.parent().unwrap().unwrap();
        self.store
            .observe(
                location,
                &folder,
                &PhotoChangeKey {
                    photo: "p".into(),
                    sidecar: None,
                },
                None,
            )
            .unwrap();
        self.store
            .apply_generated(
                location,
                &GeneratedFields {
                    description: Some("A generated caption".to_owned()),
                    tags: vec!["dog".to_owned(), "beach".to_owned()],
                    ..GeneratedFields::default()
                },
            )
            .unwrap();
    }

    async fn plan(
        &self,
        request: PhotoWriteBackRequestDto,
    ) -> (Vec<Planned>, Option<StartOperationRequestDto>) {
        let options = request.options.clone();
        let planned = self
            .planner()
            .preview(request, &CancellationToken::new())
            .await
            .unwrap();
        let operation = WriteBackPlanner::operation_request(&planned, &options);
        (planned, operation)
    }

    /// Runs the operation item by item, like the scheduler does.
    async fn run(
        &self,
        request: &StartOperationRequestDto,
    ) -> (Arc<dyn OperationExecutor>, Vec<ExecutionOutcome>) {
        let executor = plan_write_back(&self.providers, &self.hub, request).unwrap();
        let operation = Operation::new(
            OperationKind::WriteBackPhotoAnnotations,
            Vec::new(),
            None,
            ConflictPolicy::Ask,
        );
        let cancellation = CancellationToken::new();
        let plan = executor.plan(&operation, &cancellation).await.unwrap();
        let mut outcomes = Vec::new();
        for item in &plan.items {
            outcomes.push(
                executor
                    .execute(
                        &operation,
                        item,
                        None,
                        &Bytes,
                        &PauseToken::default(),
                        &cancellation,
                    )
                    .await
                    .unwrap(),
            );
        }
        (executor, outcomes)
    }

    fn follow(&self) {
        let changes = self.changes.0.lock().unwrap().clone();
        apply_changes(&self.store, &changes).unwrap();
    }
}

fn read(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn named_face(face_id: &str) -> NewFace {
    NewFace {
        face_id: face_id.to_owned(),
        bounds: FaceBounds {
            x: 0.2,
            y: 0.1,
            width: 0.2,
            height: 0.4,
        },
        score: 0.9,
    }
}

fn record_with(
    description: Option<(&str, FieldSource)>,
    tags: &[(&str, FieldSource)],
) -> PhotoRecord {
    PhotoRecord {
        location: local(
            std::path::Path::new(&std::env::temp_dir())
                .join("x.jpg")
                .as_path(),
        ),
        change_key: PhotoChangeKey {
            photo: "p".into(),
            sidecar: None,
        },
        description: description.map(|(value, source)| Sourced {
            value: value.to_owned(),
            source,
        }),
        tags: tags
            .iter()
            .map(|(value, source)| Sourced {
                value: (*value).to_owned(),
                source: *source,
            })
            .collect(),
        hierarchical_tags: Vec::new(),
        persons: vec![Sourced {
            value: "Suggested".to_owned(),
            source: FieldSource::Generated,
        }],
        faces: vec![Sourced {
            value: FaceRegion {
                name: Some("Xmp Name".to_owned()),
                kind: RegionKind::Face,
                area: NormalizedBox {
                    x: 0.5,
                    y: 0.5,
                    w: 0.1,
                    h: 0.1,
                },
            },
            source: FieldSource::Xmp,
        }],
        rating: None,
        tag_origins: vec![
            TagOrigin {
                tag: "beach".to_owned(),
                method: GenerationMethod::ZeroShot,
                score: Some(0.31),
            },
            TagOrigin {
                tag: "dog".to_owned(),
                method: GenerationMethod::ZeroShot,
                score: Some(0.6),
            },
        ],
        description_origin: Some(DescriptionOrigin {
            method: GenerationMethod::Reused,
            from: None,
        }),
    }
}

#[test]
fn only_generated_values_and_person_confirmed_names_are_candidates() {
    let record = record_with(
        Some(("From the sidecar", FieldSource::Xmp)),
        &[
            ("dog", FieldSource::Generated),
            ("holiday", FieldSource::Xmp),
        ],
    );
    let mut options = options(PhotoWriteBackTargetDto::Sidecar);
    // An XMP caption is already in a file; XMP tags are not generated; suggested names and XMP
    // face names are never written.
    let found = candidate(&record, &[], &options);
    assert_eq!(found.additions.description, None);
    assert_eq!(found.additions.tags, ["dog"]);
    assert!(found.additions.persons.is_empty() && found.additions.regions.is_empty());

    options.include_generated_tags = false;
    assert!(candidate(&record, &[], &options).additions.tags.is_empty());

    let generated = record_with(
        Some(("Reused caption", FieldSource::Generated)),
        &[
            ("dog", FieldSource::Generated),
            ("beach", FieldSource::Generated),
        ],
    );
    options.include_generated_tags = true;
    options.min_tag_score = Some(0.4);
    let found = candidate(&generated, &[], &options);
    assert_eq!(
        found.additions.description.as_deref(),
        Some("Reused caption")
    );
    assert_eq!(
        found.additions.tags,
        ["dog"],
        "the 0.31 zero-shot tag is below the floor"
    );
    assert_eq!(
        found.fields[0].method,
        Some(fm_transport_dto::PhotoGenerationMethodDto::Reused)
    );
}

#[tokio::test]
async fn a_sidecar_write_adds_missing_fields_creates_or_merges_and_leaves_originals_alone() {
    let h = Harness::new(None);
    let fresh = h.photo("fresh.jpg", b"photo bytes one");
    let merged = h.photo("merged.jpg", b"photo bytes two");
    let stem = h.photo("stem.jpg", b"photo bytes three");
    std::fs::write(h.path("merged.jpg.xmp"), LIGHTROOM_TAGS).unwrap();
    std::fs::write(h.path("stem.xmp"), LIGHTROOM_TAGS).unwrap();
    let unindexed = local(&h.path("unindexed.jpg"));
    std::fs::write(h.path("unindexed.jpg"), b"x").unwrap();
    // The scan has seen the existing sidecars.
    for (photo, sidecar) in [(&merged, "merged.jpg.xmp"), (&stem, "stem.xmp")] {
        let folder = photo.parent().unwrap().unwrap();
        h.store
            .observe(
                photo,
                &folder,
                &PhotoChangeKey {
                    photo: "p".into(),
                    sidecar: Some("old".into()),
                },
                Some(&local(&h.path(sidecar))),
            )
            .unwrap();
    }

    let (planned, operation) = h
        .plan(request(
            &[&fresh, &merged, &stem, &unindexed],
            options(PhotoWriteBackTargetDto::Sidecar),
        ))
        .await;

    let previews: Vec<_> = planned.iter().map(|planned| &planned.photo).collect();
    assert_eq!(previews[0].status, PhotoWriteBackStatusDto::Ready);
    assert!(!previews[0].target_exists);
    assert!(
        previews[0]
            .target_location
            .as_ref()
            .unwrap()
            .uri
            .ends_with("/fresh.jpg.xmp")
    );
    assert!(previews[1].target_exists);
    assert!(
        previews[1]
            .kept_fields
            .contains(&PhotoWriteBackFieldKindDto::Tag),
        "the sidecar's own keywords stay"
    );
    assert!(
        previews[1]
            .fields
            .iter()
            .all(|field| field.field != PhotoWriteBackFieldKindDto::Tag)
    );
    assert!(
        previews[2]
            .target_location
            .as_ref()
            .unwrap()
            .uri
            .ends_with("/stem.xmp"),
        "an existing photo.xmp is written in place"
    );
    assert_eq!(
        previews[3].refusal,
        Some(PhotoWriteBackRefusalDto::NotIndexed)
    );
    // Nothing is written by a preview.
    assert!(!h.path("fresh.jpg.xmp").exists());

    let (executor, outcomes) = h.run(&operation.expect("something to write")).await;
    assert!(
        outcomes
            .iter()
            .all(|o| matches!(o, ExecutionOutcome::Completed))
    );

    let created = read(&h.path("fresh.jpg.xmp"));
    let parsed = parse_xmp(created.as_bytes()).unwrap();
    assert_eq!(parsed.description.as_deref(), Some("A generated caption"));
    assert_eq!(parsed.tags, ["dog", "beach"]);

    let merged_text = read(&h.path("merged.jpg.xmp"));
    let parsed = parse_xmp(merged_text.as_bytes()).unwrap();
    assert_eq!(parsed.description.as_deref(), Some("A generated caption"));
    assert_eq!(
        parsed.tags,
        ["holiday"],
        "existing keywords are never replaced"
    );
    assert!(merged_text.contains(r#"crs:Exposure2012="+0.35""#));
    let head = LIGHTROOM_TAGS.rsplit_once("</rdf:Description>").unwrap().0;
    assert!(
        merged_text.starts_with(head),
        "untouched bytes stay byte for byte"
    );
    assert!(read(&h.path("stem.xmp")).contains("A generated caption"));
    assert!(!h.path("stem.jpg.xmp").exists());
    assert_eq!(
        std::fs::read(h.path("fresh.jpg")).unwrap(),
        b"photo bytes one"
    );

    // The index took the written files over: the same key as the next scan, fields marked.
    h.follow();
    let folder = fresh.parent().unwrap().unwrap();
    let listing = list_folder(&h.providers, &folder, &CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    for listed in match_photos(&listing.entries, &listing.revisions) {
        if [&fresh, &merged, &stem].contains(&&listed.location) {
            let record = h.store.record(&listed.location).unwrap().unwrap();
            assert_eq!(record.change_key, listed.key, "{}", listed.location.uri);
            assert!(
                h.store
                    .written_fields(&listed.location)
                    .unwrap()
                    .contains(&("description".to_owned(), "sidecar".to_owned()))
            );
        }
    }

    // Undo evidence: the new sidecar is removed, the merged ones come back from their backups.
    let undo = executor
        .undo_evidence(
            &Operation::new(
                OperationKind::WriteBackPhotoAnnotations,
                Vec::new(),
                None,
                ConflictPolicy::Ask,
            ),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let plan = undo.plan.expect("undo is available");
    assert!(
        plan.actions
            .iter()
            .any(|a| matches!(a, UndoAction::RemoveCreated { .. }))
    );
    assert_eq!(
        plan.actions
            .iter()
            .filter(|a| matches!(a, UndoAction::RestoreContent { .. }))
            .count(),
        2
    );
    assert_eq!(
        read(&h.path("merged.jpg.xmp.orig")),
        LIGHTROOM_TAGS,
        "the backup holds the previous bytes"
    );

    // Running it again changes nothing.
    let before = read(&h.path("merged.jpg.xmp"));
    let (_, again) = h
        .plan(request(
            &[&merged],
            options(PhotoWriteBackTargetDto::Sidecar),
        ))
        .await;
    assert!(again.is_none(), "nothing left to write");
    assert_eq!(read(&h.path("merged.jpg.xmp")), before);
}

#[tokio::test]
async fn a_sidecar_that_changed_after_the_preview_is_merged_not_overwritten() {
    let h = Harness::new(None);
    let photo = h.photo("late.jpg", b"x");
    let (_, operation) = h
        .plan(request(
            &[&photo],
            options(PhotoWriteBackTargetDto::Sidecar),
        ))
        .await;
    // Another tool creates the sidecar after the preview, with its own caption.
    std::fs::write(
        h.path("late.jpg.xmp"),
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:description><rdf:Alt><rdf:li xml:lang="x-default">Their caption</rdf:li></rdf:Alt></dc:description></rdf:Description></rdf:RDF></x:xmpmeta>"#,
    )
    .unwrap();

    let (_, outcomes) = h.run(&operation.unwrap()).await;

    assert!(
        outcomes
            .iter()
            .all(|o| matches!(o, ExecutionOutcome::Completed))
    );
    let parsed = parse_xmp(read(&h.path("late.jpg.xmp")).as_bytes()).unwrap();
    assert_eq!(parsed.description.as_deref(), Some("Their caption"));
    assert_eq!(parsed.tags, ["dog", "beach"]);
}

#[tokio::test]
async fn a_malformed_sidecar_is_left_alone_with_a_warning() {
    let h = Harness::new(None);
    let photo = h.photo("bad.jpg", b"x");
    std::fs::write(h.path("bad.jpg.xmp"), "<x:xmpmeta").unwrap();
    let folder = photo.parent().unwrap().unwrap();
    h.store
        .observe(
            &photo,
            &folder,
            &PhotoChangeKey {
                photo: "p".into(),
                sidecar: Some("k".into()),
            },
            Some(&local(&h.path("bad.jpg.xmp"))),
        )
        .unwrap();

    let (planned, operation) = h
        .plan(request(
            &[&photo],
            options(PhotoWriteBackTargetDto::Sidecar),
        ))
        .await;
    assert_eq!(
        planned[0].photo.refusal,
        Some(PhotoWriteBackRefusalDto::SidecarUnusable)
    );
    assert!(operation.is_none());
    assert_eq!(read(&h.path("bad.jpg.xmp")), "<x:xmpmeta");
}

#[tokio::test]
async fn the_stem_naming_convention_names_new_sidecars() {
    let h = Harness::new(None);
    let photo = h.photo("lr.jpg", b"x");
    let mut chosen = options(PhotoWriteBackTargetDto::Sidecar);
    chosen.sidecar_naming = PhotoSidecarNamingDto::StemXmp;
    let (_, operation) = h.plan(request(&[&photo], chosen)).await;
    h.run(&operation.unwrap()).await;
    assert!(h.path("lr.xmp").exists() && !h.path("lr.jpg.xmp").exists());
}

#[tokio::test]
async fn named_faces_become_people_and_regions_and_suggestions_never_do() {
    let h = Harness::new(None);
    let photo = h.photo("people.jpg", &jpeg_bytes(64, 48));
    h.store
        .replace_faces(&photo, &[named_face("f1"), named_face("f2")])
        .unwrap();
    h.store
        .assign_clusters(&[vec!["f1".to_owned()], vec!["f2".to_owned()]], &[])
        .unwrap();
    let first = h.store.cluster_of("f1").unwrap().unwrap();
    h.store.name_cluster(first, Some("Anna")).unwrap();
    // f2's cluster stays unnamed: not person-confirmed.

    let (planned, operation) = h
        .plan(request(
            &[&photo],
            options(PhotoWriteBackTargetDto::Sidecar),
        ))
        .await;
    let kinds: Vec<_> = planned[0].photo.fields.iter().map(|f| f.field).collect();
    assert!(kinds.contains(&PhotoWriteBackFieldKindDto::Person));
    assert!(kinds.contains(&PhotoWriteBackFieldKindDto::Face));
    h.run(&operation.unwrap()).await;

    let parsed = parse_xmp(read(&h.path("people.jpg.xmp")).as_bytes()).unwrap();
    assert_eq!(parsed.persons, ["Anna"]);
    assert_eq!(parsed.face_regions.len(), 1);
    let region = &parsed.face_regions[0];
    assert_eq!(region.name.as_deref(), Some("Anna"));
    assert!((region.area.x - 0.3).abs() < 1e-4 && (region.area.y - 0.3).abs() < 1e-4);
}

#[tokio::test]
async fn faces_are_skipped_with_a_warning_when_the_image_size_is_unknown() {
    let h = Harness::new(None);
    let photo = h.photo("nosize.jpg", b"not really a jpeg");
    h.store.replace_faces(&photo, &[named_face("n1")]).unwrap();
    h.store
        .assign_clusters(&[vec!["n1".to_owned()]], &[])
        .unwrap();
    let cluster = h.store.cluster_of("n1").unwrap().unwrap();
    h.store.name_cluster(cluster, Some("Bo")).unwrap();

    let (planned, _) = h
        .plan(request(
            &[&photo],
            options(PhotoWriteBackTargetDto::Sidecar),
        ))
        .await;

    let photo = &planned[0].photo;
    assert!(
        photo
            .warnings
            .contains(&PhotoWriteBackWarningDto::FacesSkippedNoImageSize)
    );
    assert!(
        photo
            .fields
            .iter()
            .any(|f| f.field == PhotoWriteBackFieldKindDto::Person)
    );
    assert!(
        photo
            .fields
            .iter()
            .all(|f| f.field != PhotoWriteBackFieldKindDto::Face)
    );
}

#[tokio::test]
async fn embedded_writes_refuse_raw_and_unsupported_formats_and_rewrite_jpegs_with_an_undoable_backup()
 {
    let h = Harness::new(None);
    let jpeg = h.photo("pic.jpg", &jpeg_bytes(32, 32));
    let raw = h.photo("shot.cr2", b"raw bytes");
    let png = h.photo("pic.png", b"png bytes");

    let (planned, operation) = h
        .plan(request(
            &[&jpeg, &raw, &png],
            options(PhotoWriteBackTargetDto::Embedded),
        ))
        .await;
    assert_eq!(
        planned[1].photo.refusal,
        Some(PhotoWriteBackRefusalDto::RawNotEmbeddable)
    );
    assert_eq!(
        planned[2].photo.refusal,
        Some(PhotoWriteBackRefusalDto::FormatUnsupported)
    );
    assert_eq!(planned[0].photo.status, PhotoWriteBackStatusDto::Ready);
    let original = std::fs::read(h.path("pic.jpg")).unwrap();

    let mut chosen = options(PhotoWriteBackTargetDto::Embedded);
    chosen.keep_backup = Some(true);
    let (_, operation_with_backup) = h.plan(request(&[&jpeg], chosen)).await;
    drop(operation);
    let (executor, outcomes) = h.run(&operation_with_backup.unwrap()).await;

    assert!(
        outcomes
            .iter()
            .all(|o| matches!(o, ExecutionOutcome::Completed))
    );
    let written = std::fs::read(h.path("pic.jpg")).unwrap();
    assert_eq!(
        fm_metadata::parse_embedded_xmp(&written)
            .unwrap()
            .unwrap()
            .description
            .as_deref(),
        Some("A generated caption")
    );
    assert_eq!(std::fs::read(h.path("pic.jpg.orig")).unwrap(), original);
    assert_eq!(std::fs::read(h.path("shot.cr2")).unwrap(), b"raw bytes");
    let undo = executor
        .undo_evidence(
            &Operation::new(
                OperationKind::WriteBackPhotoAnnotations,
                Vec::new(),
                None,
                ConflictPolicy::Ask,
            ),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let plan = undo.plan.expect("available with a backup");
    let UndoAction::RestoreContent { current, backup } = &plan.actions[0] else {
        panic!("a restore action");
    };
    crate::media::image_metadata_edit::restore_content(
        &h.providers,
        current,
        backup,
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(h.path("pic.jpg")).unwrap(), original);
}

#[tokio::test]
async fn embedded_writes_on_a_cloud_drive_need_the_warning_accepted() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Trip").await;
    fixture
        .create_file("Trip", "beach.jpg", &jpeg_bytes(40, 30))
        .await;
    let h = Harness::new(Some(&fixture));
    let photo = onedrive("Trip/beach.jpg");
    h.index(&photo);

    let mut chosen = options(PhotoWriteBackTargetDto::Embedded);
    chosen.accept_embedded_warning = false;
    let (planned, none) = h.plan(request(&[&photo], chosen)).await;
    assert_eq!(
        planned[0].photo.refusal,
        Some(PhotoWriteBackRefusalDto::EmbeddedWarningNotAccepted)
    );
    assert!(
        planned[0]
            .photo
            .warnings
            .contains(&PhotoWriteBackWarningDto::CloudReupload)
    );
    assert!(none.is_none());

    let (planned, operation) = h
        .plan(request(
            &[&photo],
            options(PhotoWriteBackTargetDto::Embedded),
        ))
        .await;
    assert_eq!(planned[0].photo.status, PhotoWriteBackStatusDto::Ready);
    h.run(&operation.unwrap()).await;
    let uploaded = fixture.file_content("Trip/beach.jpg").await.unwrap();
    assert!(
        fm_metadata::parse_embedded_xmp(&uploaded)
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn on_the_fake_graph_a_sidecar_is_uploaded_and_an_existing_one_is_merged() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Trip").await;
    fixture
        .create_file("Trip", "new.jpg", &jpeg_bytes(40, 30))
        .await;
    fixture
        .create_file("Trip", "old.jpg", &jpeg_bytes(40, 30))
        .await;
    fixture
        .create_file("Trip", "old.jpg.xmp", LIGHTROOM_TAGS.as_bytes())
        .await;
    let h = Harness::new(Some(&fixture));
    let fresh = onedrive("Trip/new.jpg");
    let existing = onedrive("Trip/old.jpg");
    h.index(&fresh);
    h.index(&existing);
    h.store
        .observe(
            &existing,
            &existing.parent().unwrap().unwrap(),
            &PhotoChangeKey {
                photo: "p".into(),
                sidecar: Some("k".into()),
            },
            Some(&onedrive("Trip/old.jpg.xmp")),
        )
        .unwrap();

    let (_, operation) = h
        .plan(request(
            &[&fresh, &existing],
            options(PhotoWriteBackTargetDto::Sidecar),
        ))
        .await;
    let (_, outcomes) = h.run(&operation.unwrap()).await;

    assert!(
        outcomes
            .iter()
            .all(|o| matches!(o, ExecutionOutcome::Completed))
    );
    let uploaded = fixture
        .file_content("Trip/new.jpg.xmp")
        .await
        .expect("uploaded");
    assert_eq!(
        parse_xmp(&uploaded).unwrap().description.as_deref(),
        Some("A generated caption")
    );
    let merged =
        String::from_utf8(fixture.file_content("Trip/old.jpg.xmp").await.unwrap()).unwrap();
    assert!(merged.contains(r#"crs:Exposure2012="+0.35""#));
    assert_eq!(parse_xmp(merged.as_bytes()).unwrap().tags, ["holiday"]);
    assert!(
        fixture.exists("Trip/old.jpg.xmp.orig").await,
        "backup beside the sidecar"
    );
    // The photos themselves were not touched.
    h.follow();
    assert!(
        h.store
            .written_fields(&fresh)
            .unwrap()
            .iter()
            .any(|(k, _)| k == "description")
    );
    let record = h.store.record(&fresh).unwrap().unwrap();
    assert!(
        record
            .change_key
            .sidecar
            .as_deref()
            .is_some_and(|key| key.starts_with("rev:"))
    );
    assert!(record.has(PhotoField::Description));
}

#[tokio::test]
async fn the_provider_description_is_written_on_personal_accounts_only() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Trip").await;
    fixture.create_file("Trip", "a.jpg", b"a").await;
    fixture.create_file("Trip", "b.jpg", b"b").await;
    let h = Harness::new(Some(&fixture));
    let photo = onedrive("Trip/a.jpg");
    let described = onedrive("Trip/b.jpg");
    h.index(&photo);
    h.index(&described);

    let chosen = options(PhotoWriteBackTargetDto::ProviderDescription);
    let (planned, operation) = h.plan(request(&[&photo, &described], chosen.clone())).await;
    assert_eq!(planned[0].photo.status, PhotoWriteBackStatusDto::Ready);
    assert!(
        planned[0]
            .photo
            .fields
            .iter()
            .all(|f| f.field == PhotoWriteBackFieldKindDto::Description),
        "only the caption has a place in the provider property"
    );
    let operation = operation.unwrap();
    let (executor, _) = h.run(&operation).await;
    assert_eq!(
        fixture.description_of("Trip/a.jpg").await.as_deref(),
        Some("A generated caption")
    );
    let undo = executor
        .undo_evidence(
            &Operation::new(
                OperationKind::WriteBackPhotoAnnotations,
                Vec::new(),
                None,
                ConflictPolicy::Ask,
            ),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(
        undo.plan.is_none(),
        "a provider property cannot be put back"
    );

    // A description the item already has is not overwritten.
    h.run(&operation).await;
    assert_eq!(
        fixture.description_of("Trip/a.jpg").await.as_deref(),
        Some("A generated caption")
    );

    fixture.set_drive_type("business").await;
    let (planned, none) = h.plan(request(&[&photo], chosen)).await;
    assert_eq!(
        planned[0].photo.refusal,
        Some(PhotoWriteBackRefusalDto::DescriptionNotForThisAccount)
    );
    assert!(none.is_none());

    // The local disk has no such property.
    let local_photo = h.photo("local.jpg", b"x");
    let (planned, _) = h
        .plan(request(
            &[&local_photo],
            options(PhotoWriteBackTargetDto::ProviderDescription),
        ))
        .await;
    assert_eq!(
        planned[0].photo.refusal,
        Some(PhotoWriteBackRefusalDto::DescriptionUnsupported)
    );
}

#[tokio::test]
async fn the_operation_engine_runs_the_write_back_and_the_index_follows_it() {
    use fm_transport_dto::{OperationStateDto, RuntimeKindDto};

    let h = Harness::new(None);
    let photo = h.photo("engine.jpg", b"x");
    let service = crate::FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        h.dir.path().join("workspaces"),
        h.dir.path().join("settings"),
    )
    .with_photo_data_root(h.dir.path().join("data"));
    let (_, operation) = h
        .plan(request(
            &[&photo],
            options(PhotoWriteBackTargetDto::Sidecar),
        ))
        .await;

    let started = service.start_operation(operation.unwrap(), None).unwrap();
    for _ in 0..500 {
        if service.get_operation(started.id.into()).unwrap().state == OperationStateDto::Completed {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        service.get_operation(started.id.into()).unwrap().state,
        OperationStateDto::Completed
    );
    assert!(read(&h.path("engine.jpg.xmp")).contains("A generated caption"));
    for _ in 0..500 {
        if !h.store.written_fields(&photo).unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(
        h.store
            .written_fields(&photo)
            .unwrap()
            .contains(&("description".to_owned(), "sidecar".to_owned()))
    );
}
