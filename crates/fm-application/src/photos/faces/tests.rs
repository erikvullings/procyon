//! Tests of faces, clusters and people (task 0427): a fake detector/recogniser with deterministic
//! vectors, a real index, real local photos and the real stage.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fm_domain::Location;
use fm_metadata::{FaceRegion, NormalizedBox, PhotoAnnotations, RegionKind};
use tokio_util::sync::CancellationToken;

use super::store::match_xmp_regions;
use super::{
    ClusterId, DetectedFace, FACE_STAGE, FaceBounds, FaceStage, FacesGate, PhotoFaceBackend,
    PhotoFaceService,
};
use crate::photos::caption::known_people;
use crate::photos::job::{
    PhotoAnnotationService, PhotoConsent, PhotoJobConfig, PhotoJobProgress, PhotoJobStatus,
};
use crate::photos::model::PhotoChangeKey;
use crate::photos::stage::{
    AnnotationStage, PhotoTarget, StageContext, StageError, UnavailableReason,
};
use crate::photos::store::PhotoAnnotationStore;
use crate::photos::test_support::{local, registry};
use crate::photos::vectors::PhotoVectorError;

const DIMENSIONS: usize = 6;

/// A flat 96 x 64 JPEG that tells the fake detector how many faces to find and who they are.
fn solid(faces: u32, base: u32) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(
        96,
        64,
        image::Rgb([(40 * faces) as u8, (40 * base) as u8, 0]),
    );
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Jpeg,
        )
        .expect("encode");
    bytes
}

/// Reads "faces" from the image colour (see [`solid`]): red `40 * n` is `n` faces, green `40 * k`
/// makes face `i` the identity `(k + i) % 6`. Identities are directions in six dimensions, so equal
/// identities are near and different ones far.
#[derive(Default)]
struct FakeFaces {
    vectors: Mutex<BTreeMap<String, Vec<f32>>>,
    detections: Mutex<u32>,
    deleted: Mutex<Vec<String>>,
    unavailable: AtomicBool,
    gate: AtomicBool,
}

impl FakeFaces {
    fn vector(identity: usize) -> Vec<f32> {
        let mut vector = [0.02_f32; DIMENSIONS];
        vector[identity % DIMENSIONS] = 1.0;
        let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
        vector.iter().map(|v| v / norm).collect()
    }

    fn stored(&self) -> Vec<String> {
        self.vectors.lock().unwrap().keys().cloned().collect()
    }
}

impl FacesGate for FakeFaces {
    fn enabled(&self) -> bool {
        self.gate.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl PhotoFaceBackend for FakeFaces {
    async fn available(&self) -> Result<(), PhotoVectorError> {
        if self.unavailable.load(Ordering::SeqCst) {
            Err(PhotoVectorError::Unavailable)
        } else {
            Ok(())
        }
    }

    async fn detect(
        &self,
        photo_vector_id: &str,
        content: Vec<u8>,
        previous_faces: usize,
    ) -> Result<Vec<DetectedFace>, PhotoVectorError> {
        *self.detections.lock().unwrap() += 1;
        let image = image::load_from_memory(&content)
            .map_err(|error| PhotoVectorError::Failed(error.to_string()))?;
        let centre = image
            .to_rgb8()
            .get_pixel(image.width() / 2, image.height() / 2)
            .0;
        let count = (usize::from(centre[0]) + 20) / 40;
        let base = (usize::from(centre[1]) + 20) / 40;
        let mut vectors = self.vectors.lock().unwrap();
        for index in count..previous_faces {
            vectors.remove(&format!("{photo_vector_id}-f{index}"));
        }
        Ok((0..count)
            .map(|index| {
                let face_id = format!("{photo_vector_id}-f{index}");
                vectors.insert(face_id.clone(), Self::vector(base + index));
                DetectedFace {
                    face_id,
                    bounds: FaceBounds {
                        x: 0.1 + 0.3 * index as f32,
                        y: 0.2,
                        width: 0.2,
                        height: 0.3,
                    },
                    score: 0.9 - 0.01 * index as f32,
                }
            })
            .collect())
    }

    async fn neighbours(
        &self,
        face_id: &str,
        maximum: u32,
    ) -> Result<Vec<(String, f64)>, PhotoVectorError> {
        let vectors = self.vectors.lock().unwrap();
        let Some(own) = vectors.get(face_id) else {
            return Ok(Vec::new());
        };
        let mut hits: Vec<(String, f64)> = vectors
            .iter()
            .filter(|(id, _)| id.as_str() != face_id)
            .map(|(id, vector)| {
                let dot: f32 = own.iter().zip(vector).map(|(a, b)| a * b).sum();
                (id.clone(), f64::from(dot))
            })
            .collect();
        hits.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        hits.truncate(maximum as usize);
        Ok(hits)
    }

    async fn delete(&self, face_ids: Vec<String>) -> Result<(), PhotoVectorError> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(PhotoVectorError::Unavailable);
        }
        let mut vectors = self.vectors.lock().unwrap();
        for id in face_ids {
            vectors.remove(&id);
            self.deleted.lock().unwrap().push(id);
        }
        Ok(())
    }
}

struct AllowAll;

impl PhotoConsent for AllowAll {
    fn allows(&self, _folder: &Location) -> bool {
        true
    }
}

struct Excluding(PathBuf);

impl PhotoConsent for Excluding {
    fn allows(&self, folder: &Location) -> bool {
        !folder
            .uri
            .contains(&self.0.to_string_lossy().replace('\\', "/"))
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    store: Arc<PhotoAnnotationStore>,
    fake: Arc<FakeFaces>,
    service: Arc<PhotoFaceService>,
    stage: FaceStage,
}

fn fixture_with(consent: Arc<dyn PhotoConsent>) -> Fixture {
    let dir = tempfile::tempdir().expect("dir");
    let store = Arc::new(PhotoAnnotationStore::open(&dir.path().join("semantic")).expect("store"));
    let fake = Arc::new(FakeFaces::default());
    fake.gate.store(true, Ordering::SeqCst);
    let service = Arc::new(PhotoFaceService::new(
        Arc::clone(&store),
        Arc::clone(&fake) as Arc<dyn PhotoFaceBackend>,
        consent,
        Arc::new(registry(None)),
        dir.path().join("tmp"),
    ));
    let stage = FaceStage::new(
        Arc::clone(&store),
        Arc::clone(&fake) as Arc<dyn PhotoFaceBackend>,
        Arc::clone(&fake) as Arc<dyn FacesGate>,
        Arc::clone(&service),
    );
    Fixture {
        dir,
        store,
        fake,
        service,
        stage,
    }
}

fn fixture() -> Fixture {
    fixture_with(Arc::new(AllowAll))
}

impl Fixture {
    fn album(&self) -> PathBuf {
        let album = self.dir.path().join("album");
        std::fs::create_dir_all(&album).expect("album");
        album
    }

    /// Writes a photo of `faces` faces whose first face is identity `base`, indexes it and runs
    /// the face stage on it.
    async fn photo(&self, name: &str, faces: u32, base: u32) -> Location {
        let path = self.album().join(name);
        std::fs::write(&path, solid(faces, base)).expect("write");
        let location = local(&path);
        self.index(&location);
        self.run_stage(&location).await.expect("stage");
        location
    }

    fn index(&self, photo: &Location) {
        let folder = photo.parent().expect("parent").expect("folder");
        self.store
            .observe(
                photo,
                &folder,
                &PhotoChangeKey {
                    photo: format!("key-{}", photo.uri),
                    sidecar: None,
                },
                None,
            )
            .expect("observe");
    }

    async fn run_stage(&self, photo: &Location) -> Result<(), StageError> {
        let providers = registry(None);
        let record = self.store.record(photo).expect("record").expect("indexed");
        let target = PhotoTarget {
            location: photo.clone(),
            sidecar: None,
            modified_at_ms: 0,
            size_bytes: None,
        };
        let temp = self.dir.path().join("tmp");
        let token = CancellationToken::new();
        self.stage
            .run(&StageContext {
                providers: &providers,
                photo: &target,
                record: &record,
                temp_dir: &temp,
                cancellation: &token,
            })
            .await
            .map(|_| ())
    }

    fn partition(&self) -> Vec<Vec<String>> {
        let page = self.service.list_clusters(0, 200).expect("clusters");
        let mut groups: Vec<Vec<String>> = page
            .clusters
            .iter()
            .map(|cluster| {
                let mut faces = self.store.cluster_face_ids(cluster.id).expect("faces");
                faces.sort();
                faces
            })
            .collect();
        groups.sort();
        groups
    }

    fn face_ids(&self, photo: &Location) -> Vec<String> {
        self.store
            .faces_of(photo)
            .expect("faces")
            .into_iter()
            .map(|face| face.face_id)
            .collect()
    }
}

#[tokio::test]
async fn faces_of_the_same_person_cluster_across_photos_added_in_any_order() {
    // Anna is identity 1, Bob 2, Carol 3; a group photo has Anna and Bob (identities 1, 2).
    let order_a: Vec<(&str, u32, u32)> = vec![
        ("a1.jpg", 1, 1),
        ("b1.jpg", 1, 2),
        ("group.jpg", 2, 1),
        ("a2.jpg", 1, 1),
        ("c1.jpg", 1, 3),
        ("b2.jpg", 1, 2),
    ];
    let mut order_b = order_a.clone();
    order_b.reverse();
    let mut partitions = Vec::new();
    for order in [order_a, order_b] {
        let f = fixture();
        let mut locations = BTreeMap::new();
        for (name, faces, base) in order {
            locations.insert(name, f.photo(name, faces, base).await);
        }
        let faces_of = |name: &str| f.face_ids(&locations[name]);
        let anna = vec![
            faces_of("a1.jpg")[0].clone(),
            faces_of("a2.jpg")[0].clone(),
            faces_of("group.jpg")[0].clone(),
        ];
        let bob = vec![
            faces_of("b1.jpg")[0].clone(),
            faces_of("b2.jpg")[0].clone(),
            faces_of("group.jpg")[1].clone(),
        ];
        let carol = vec![faces_of("c1.jpg")[0].clone()];
        let found = f.partition();
        assert_eq!(found.len(), 3, "three people: {found:?}");
        for person in [anna, bob, carol] {
            let mut person = person;
            person.sort();
            assert!(found.contains(&person), "{person:?} in {found:?}");
        }
        // Largest cluster first, ties by id; every face is in exactly one cluster.
        let page = f.service.list_clusters(0, 10).expect("page");
        assert_eq!(page.total, 3);
        assert_eq!(page.clusters[0].face_count, 3);
        assert_eq!(page.clusters[2].face_count, 1);
        assert!(page.clusters.iter().all(|c| !c.sample_face_ids.is_empty()));
        // The partition by *photo name* is the same whatever the arrival order.
        let by_name: Vec<Vec<&str>> = {
            let mut groups: Vec<Vec<&str>> = Vec::new();
            for cluster in &page.clusters {
                let mut names: Vec<&str> = f
                    .store
                    .cluster_face_ids(cluster.id)
                    .expect("faces")
                    .iter()
                    .map(|id| {
                        locations
                            .iter()
                            .find(|(_, location)| f.face_ids(location).contains(id))
                            .map(|(name, _)| *name)
                            .expect("photo")
                    })
                    .collect();
                names.sort_unstable();
                groups.push(names);
            }
            groups.sort();
            groups
        };
        partitions.push(by_name);
    }
    assert_eq!(partitions[0], partitions[1]);
}

#[tokio::test]
async fn the_stage_is_resumable_replaces_faces_and_drops_ones_that_vanished() {
    let f = fixture();
    let photo = f.photo("group.jpg", 3, 1).await;
    assert_eq!(f.store.face_count(&photo).unwrap(), 3);
    assert_eq!(f.fake.stored().len(), 3);
    // The photo is replaced by one with a single face: old faces go from the worker too.
    std::fs::write(f.album().join("group.jpg"), solid(1, 1)).unwrap();
    f.run_stage(&photo).await.expect("again");
    assert_eq!(f.store.face_count(&photo).unwrap(), 1);
    assert_eq!(f.fake.stored().len(), 1);
}

#[tokio::test]
async fn a_stage_that_is_off_needs_nothing_and_an_unavailable_worker_is_reported_not_failed() {
    let f = fixture();
    let photo_path = f.album().join("p.jpg");
    std::fs::write(&photo_path, solid(1, 1)).unwrap();
    let photo = local(&photo_path);
    f.index(&photo);
    let record = f.store.record(&photo).unwrap().unwrap();
    f.fake.gate.store(false, Ordering::SeqCst);
    assert!(!f.stage.is_needed(&record), "off by default");
    f.fake.gate.store(true, Ordering::SeqCst);
    assert!(f.stage.is_needed(&record));
    f.fake.unavailable.store(true, Ordering::SeqCst);
    assert!(matches!(
        f.run_stage(&photo).await,
        Err(StageError::Unavailable(UnavailableReason::FacesUnavailable))
    ));
    assert_eq!(
        *f.fake.detections.lock().unwrap(),
        0,
        "nothing was read or sent"
    );
    assert_eq!(f.store.face_count(&photo).unwrap(), 0);
}

fn region(name: Option<&str>, x: f64, y: f64, w: f64, h: f64) -> FaceRegion {
    FaceRegion {
        name: name.map(str::to_owned),
        kind: RegionKind::Face,
        area: NormalizedBox { x, y, w, h },
    }
}

#[test]
fn xmp_regions_are_matched_to_faces_by_overlap_one_to_one_and_in_any_order() {
    let faces = vec![
        (
            "f0".to_owned(),
            FaceBounds {
                x: 0.1,
                y: 0.2,
                width: 0.2,
                height: 0.3,
            },
        ),
        (
            "f1".to_owned(),
            FaceBounds {
                x: 0.4,
                y: 0.2,
                width: 0.2,
                height: 0.3,
            },
        ),
    ];
    // Centre boxes: the first covers f0 almost exactly, the second f1 a little offset, a third
    // region (unnamed) and a fourth far away (named, no face there).
    let regions = vec![
        region(Some("Bob"), 0.52, 0.36, 0.2, 0.3),
        region(None, 0.2, 0.35, 0.2, 0.3),
        region(Some("Anna"), 0.2, 0.35, 0.2, 0.3),
        region(Some("Nobody"), 0.9, 0.9, 0.05, 0.05),
    ];
    let forward = match_xmp_regions(&faces, &regions);
    assert_eq!(
        forward,
        vec![
            ("f0".to_owned(), "Anna".to_owned()),
            ("f1".to_owned(), "Bob".to_owned())
        ]
    );
    let mut reversed_faces = faces.clone();
    reversed_faces.reverse();
    let mut reversed_regions = regions;
    reversed_regions.reverse();
    assert_eq!(
        match_xmp_regions(&reversed_faces, &reversed_regions),
        forward
    );
    // Below the overlap threshold nothing matches.
    assert!(match_xmp_regions(&faces, &[region(Some("Far"), 0.95, 0.9, 0.2, 0.3)]).is_empty());
}

#[tokio::test]
async fn xmp_names_seed_suggestions_but_never_name_a_cluster_and_are_never_overwritten() {
    let f = fixture();
    let first = f.photo("a1.jpg", 1, 1).await;
    let second = f.photo("a2.jpg", 1, 1).await;
    // The sidecar of the first photo names its face (the detected box is x 0.1..0.3, y 0.2..0.5).
    f.store
        .apply_xmp(
            &first,
            &PhotoAnnotations {
                face_regions: vec![region(Some("Anna"), 0.2, 0.35, 0.2, 0.3)],
                ..PhotoAnnotations::default()
            },
        )
        .unwrap();
    let face = &f.store.faces_of(&first).unwrap()[0];
    assert_eq!(face.xmp_name.as_deref(), Some("Anna"));
    assert_eq!(f.store.faces_of(&second).unwrap()[0].xmp_name, None);

    let cluster = &f.service.list_clusters(0, 10).unwrap().clusters[0];
    assert_eq!(cluster.face_count, 2);
    assert_eq!(cluster.name, None, "naming is never automatic");
    assert_eq!(cluster.suggested_name.as_deref(), Some("Anna"));
    // The second photo's people do not include the suggestion.
    assert!(known_people(&f.store.record(&second).unwrap().unwrap()).is_empty());

    // The person confirms with a different spelling: the XMP region keeps its own name.
    f.service
        .name_cluster(cluster.id, Some("  Annie  Smith "))
        .unwrap();
    let record = f.store.record(&first).unwrap().unwrap();
    assert_eq!(record.faces[0].value.name.as_deref(), Some("Anna"));
    assert!(known_people(&record).contains(&"Anna".to_owned()));
    assert!(known_people(&record).contains(&"Annie Smith".to_owned()));
    // The cluster name reaches the other member photo's caption prompt too.
    assert_eq!(
        known_people(&f.store.record(&second).unwrap().unwrap()),
        vec!["Annie Smith".to_owned()]
    );
    // A later sidecar import still never touches the cluster name.
    f.store
        .apply_xmp(&second, &PhotoAnnotations::default())
        .unwrap();
    assert_eq!(
        f.service.list_clusters(0, 10).unwrap().clusters[0]
            .name
            .as_deref(),
        Some("Annie Smith")
    );
}

#[tokio::test]
async fn photos_with_a_name_are_found_by_cluster_label_and_xmp_name_within_consent() {
    let f = fixture_with(Arc::new(Excluding(PathBuf::from("private"))));
    let open = f.photo("a1.jpg", 1, 1).await;
    let other = f.photo("b1.jpg", 1, 2).await;
    let cluster = f.store.clusters(0, 10).unwrap();
    let anna = cluster
        .iter()
        .find(|c| f.store.cluster_face_ids(c.id).unwrap() == f.face_ids(&open))
        .unwrap()
        .id;
    f.service.name_cluster(anna, Some("Anna")).unwrap();
    let hits = f.service.search_people("photos with anna", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].location, open);
    assert!(
        f.service
            .search_people("photos with carol", 10)
            .unwrap()
            .is_empty()
    );
    // An XMP-only name finds its photo too (a seed), without any cluster name.
    f.store
        .apply_xmp(
            &other,
            &PhotoAnnotations {
                face_regions: vec![region(Some("Bob"), 0.2, 0.35, 0.2, 0.3)],
                ..PhotoAnnotations::default()
            },
        )
        .unwrap();
    assert_eq!(
        f.service.search_people("bob", 10).unwrap()[0].location,
        other
    );
    // Two-word names need both words.
    f.service.name_cluster(anna, Some("Anna Smith")).unwrap();
    assert!(f.service.search_people("anna", 10).unwrap().is_empty());
    assert_eq!(f.service.search_people("anna smith", 10).unwrap().len(), 1);
}

#[tokio::test]
async fn merge_split_and_reject_edit_clusters_and_names_follow_the_members() {
    let f = fixture();
    let a1 = f.photo("a1.jpg", 1, 1).await;
    f.photo("a2.jpg", 1, 1).await;
    f.photo("a3.jpg", 1, 1).await;
    let b1 = f.photo("b1.jpg", 1, 2).await;
    let page = f.service.list_clusters(0, 10).unwrap();
    assert_eq!(page.total, 2);
    let (big, small) = (page.clusters[0].id, page.clusters[1].id);
    assert_eq!(page.clusters[0].face_count, 3);

    // Split one face off the big cluster: a new unnamed cluster; the name stays with the rest.
    f.service.name_cluster(big, Some("Anna")).unwrap();
    let moved = f.face_ids(&a1);
    let created = f.service.split_cluster(big, &moved).unwrap();
    assert_ne!(created, big);
    assert_eq!(f.store.cluster_face_ids(big).unwrap().len(), 2);
    assert_eq!(f.store.cluster_face_ids(created).unwrap(), moved);
    assert_eq!(
        f.store.record(&a1).unwrap().unwrap().persons.len(),
        0,
        "the split face is unnamed"
    );
    // Splitting everything, or faces from elsewhere, is refused.
    let all = f.store.cluster_face_ids(big).unwrap();
    assert!(f.service.split_cluster(big, &all).is_err());
    assert!(f.service.split_cluster(big, &moved).is_err());

    // Merge the split-off cluster back: the target keeps its name, members and photos follow.
    f.service
        .merge_clusters(big, &[created, created, ClusterId(9999)])
        .unwrap();
    assert_eq!(f.store.cluster_face_ids(big).unwrap().len(), 3);
    assert_eq!(f.service.list_clusters(0, 10).unwrap().total, 2);
    assert_eq!(
        known_people(&f.store.record(&a1).unwrap().unwrap()),
        vec!["Anna".to_owned()]
    );
    // Merging into an unknown target is an error; an unnamed target takes a named source's name.
    assert!(f.service.merge_clusters(ClusterId(9999), &[big]).is_err());
    f.service.merge_clusters(small, &[big]).unwrap();
    let merged = &f.service.list_clusters(0, 10).unwrap().clusters[0];
    assert_eq!(
        (merged.id, merged.name.as_deref(), merged.face_count),
        (small, Some("Anna"), 4)
    );

    // Reject one face: it leaves the cluster for good and never clusters again.
    let rejected_face = f.face_ids(&b1);
    assert_eq!(f.service.reject_faces(&rejected_face).unwrap(), 1);
    assert_eq!(f.service.reject_faces(&rejected_face).unwrap(), 0);
    f.service.cluster_pending().await.unwrap();
    assert_eq!(f.store.cluster_of(&rejected_face[0]).unwrap(), None);
    assert_eq!(
        f.service.list_clusters(0, 10).unwrap().clusters[0].face_count,
        3
    );
    assert!(
        f.service
            .face_crop(&rejected_face[0], None, &CancellationToken::new())
            .await
            .is_err()
    );
    // Rejecting a cluster removes it with its faces.
    assert_eq!(f.service.reject_cluster(small).unwrap(), 3);
    assert_eq!(f.service.list_clusters(0, 10).unwrap().total, 0);
}

#[tokio::test]
async fn edits_by_the_person_are_never_undone_by_later_clustering() {
    let f = fixture();
    let a1 = f.photo("a1.jpg", 1, 1).await;
    f.photo("a2.jpg", 1, 1).await;
    let cluster = f.service.list_clusters(0, 10).unwrap().clusters[0].id;
    let moved = f.face_ids(&a1);
    let created = f.service.split_cluster(cluster, &moved).unwrap();
    // A third Anna arrives: she joins one of the two clusters, and nobody is moved or merged.
    let a3 = f.photo("a3.jpg", 1, 1).await;
    assert_eq!(
        f.store.cluster_face_ids(created).unwrap().len()
            + f.store.cluster_face_ids(cluster).unwrap().len(),
        3
    );
    assert_eq!(
        f.store.cluster_of(&f.face_ids(&a1)[0]).unwrap(),
        Some(created)
    );
    assert!(f.store.cluster_of(&f.face_ids(&a3)[0]).unwrap().is_some());
    assert_eq!(f.service.list_clusters(0, 10).unwrap().total, 2);
}

#[tokio::test]
async fn exclusion_vanished_photos_deletion_and_moves_keep_rows_and_vectors_consistent() {
    let f = fixture();
    let keep = f.photo("keep.jpg", 1, 1).await;
    let gone = f.photo("gone.jpg", 2, 2).await;
    let moved = f.photo("moved.jpg", 1, 3).await;
    let folder = keep.parent().unwrap().unwrap();
    assert_eq!(f.fake.stored().len(), 4);

    // A photo that vanished from its folder: rows gone, vectors queued, then drained.
    let keep_set = [keep.uri.clone(), moved.uri.clone()].into_iter().collect();
    f.store.prune_folder(&folder, &keep_set).unwrap();
    assert_eq!(f.store.face_count(&gone).unwrap(), 0);
    assert_eq!(f.store.pending_face_deletes(10).unwrap().len(), 2);
    assert_eq!(
        f.fake.stored().len(),
        4,
        "the worker still has them until drained"
    );
    assert_eq!(f.service.drain_face_deletes().await.unwrap(), 2);
    assert_eq!(f.fake.stored().len(), 2);
    assert!(f.store.pending_face_deletes(10).unwrap().is_empty());

    // A move re-keys the photo: faces, clusters and vector ids stay.
    let before = f.face_ids(&moved);
    let target = folder.join("renamed.jpg").unwrap();
    f.store.relocate(&moved, &target).unwrap();
    assert_eq!(f.face_ids(&target), before);
    assert_eq!(f.store.face_count(&moved).unwrap(), 0);
    assert!(f.store.pending_face_deletes(10).unwrap().is_empty());
    assert!(f.fake.stored().contains(&before[0]));

    // Deleting by Procyon and excluding a folder queue the vectors in the same transaction.
    f.store.forget(&target).unwrap();
    assert_eq!(f.store.pending_face_deletes(10).unwrap(), before);
    f.store.remove_under(&folder).unwrap();
    assert_eq!(f.store.pending_face_deletes(10).unwrap().len(), 2);
    assert_eq!(
        f.store.clusters(0, 10).unwrap().len(),
        0,
        "clusters of excluded photos are gone"
    );
    assert_eq!(f.service.drain_face_deletes().await.unwrap(), 2);
    assert!(f.fake.stored().is_empty());
}

#[tokio::test]
async fn an_unreachable_worker_keeps_deletions_queued_and_the_next_drain_finishes_them() {
    let f = fixture();
    let photo = f.photo("p.jpg", 1, 1).await;
    f.store.forget(&photo).unwrap();
    f.fake.unavailable.store(true, Ordering::SeqCst);
    assert_eq!(f.service.drain_face_deletes().await.unwrap(), 0);
    assert!(f.service.deletes_pending().unwrap());
    f.fake.unavailable.store(false, Ordering::SeqCst);
    assert_eq!(f.service.drain_face_deletes().await.unwrap(), 1);
    assert!(!f.service.deletes_pending().unwrap());
}

#[tokio::test]
async fn erasing_all_face_data_removes_rows_names_clusters_vectors_and_stage_marks() {
    let f = fixture();
    let photo = f.photo("p.jpg", 2, 1).await;
    f.store.mark_stage_done(&photo, FACE_STAGE).unwrap();
    let cluster = f.service.list_clusters(0, 10).unwrap().clusters[0].id;
    f.service.name_cluster(cluster, Some("Anna")).unwrap();
    assert!(f.store.has_face_data().unwrap());

    assert!(f.service.erase_all().await.unwrap());
    assert!(f.fake.stored().is_empty());
    assert!(!f.store.has_face_data().unwrap());
    assert_eq!(f.store.face_count(&photo).unwrap(), 0);
    assert!(
        !f.store.is_stage_done(&photo, FACE_STAGE).unwrap(),
        "enabling again re-detects"
    );
    assert!(
        f.store.record(&photo).unwrap().unwrap().persons.is_empty(),
        "no stale label"
    );
    // Erasing again is harmless.
    assert!(f.service.erase_all().await.unwrap());

    // With the worker unreachable the vectors stay queued and the answer says so.
    let again = f.photo("q.jpg", 1, 1).await;
    f.fake.unavailable.store(true, Ordering::SeqCst);
    assert!(!f.service.erase_all().await.unwrap());
    assert_eq!(f.store.pending_face_deletes(10).unwrap().len(), 1);
    drop(again);
}

#[tokio::test]
async fn a_face_crop_is_a_bounded_jpeg_cut_from_the_photo_with_consent_checked_at_read_time() {
    let f = fixture();
    let photo = f.photo("p.jpg", 2, 1).await;
    let face = f.face_ids(&photo)[0].clone();
    let bytes = f
        .service
        .face_crop(&face, Some(64), &CancellationToken::new())
        .await
        .unwrap();
    let crop = image::load_from_memory(&bytes).unwrap();
    assert!(crop.width().max(crop.height()) <= 64);
    assert!(crop.width() > 0 && crop.height() > 0);
    // Oversized requests are clamped; unknown faces are not found.
    let big = f
        .service
        .face_crop(&face, Some(100_000), &CancellationToken::new())
        .await
        .unwrap();
    assert!(image::load_from_memory(&big).unwrap().width() <= 512);
    assert!(matches!(
        f.service
            .face_crop("nope", None, &CancellationToken::new())
            .await,
        Err(super::service::FaceServiceError::NotFound)
    ));
    // A folder that lost consent serves no crop.
    let denied = fixture_with(Arc::new(Excluding(PathBuf::from("album"))));
    let hidden = denied.photo("p.jpg", 1, 1).await;
    let id = denied.face_ids(&hidden)[0].clone();
    assert!(matches!(
        denied
            .service
            .face_crop(&id, None, &CancellationToken::new())
            .await,
        Err(super::service::FaceServiceError::NoConsent)
    ));
}

fn job_service(f: &Fixture, root: &Path) -> PhotoAnnotationService {
    let _ = root;
    PhotoAnnotationService::new(
        Arc::new(registry(None)),
        Arc::clone(&f.store),
        Arc::new(AllowAll),
        vec![Arc::new(FaceStage::new(
            Arc::clone(&f.store),
            Arc::clone(&f.fake) as Arc<dyn PhotoFaceBackend>,
            Arc::clone(&f.fake) as Arc<dyn FacesGate>,
            Arc::clone(&f.service),
        ))],
        PhotoJobConfig {
            concurrency: 4,
            read_embedded_xmp: false,
            deferred_concurrency: 1,
            temp_dir: f.dir.path().join("job-tmp"),
        },
    )
}

async fn finish(service: &PhotoAnnotationService, root: &Location) -> PhotoJobProgress {
    let id = service.start(root.clone()).expect("start");
    for _ in 0..400 {
        let progress = service.progress(id).expect("progress");
        if progress.status != PhotoJobStatus::Running {
            return progress;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the job did not finish");
}

#[tokio::test]
async fn a_job_runs_the_stage_only_when_turned_on_resumes_and_clusters_concurrent_photos() {
    let f = fixture();
    let album = f.album();
    for (name, faces, base) in [
        ("a1.jpg", 1, 1),
        ("a2.jpg", 1, 1),
        ("b1.jpg", 1, 2),
        ("g.jpg", 2, 1),
        ("b2.jpg", 1, 2),
    ] {
        std::fs::write(album.join(name), solid(faces, base)).unwrap();
    }
    let service = job_service(&f, &album);
    let root = local(&album);

    // Off: nothing is read, nothing is sent, nothing is stored.
    f.fake.gate.store(false, Ordering::SeqCst);
    let off = finish(&service, &root).await;
    assert_eq!(off.discovered, 5);
    assert_eq!(*f.fake.detections.lock().unwrap(), 0);
    assert!(!f.store.has_face_data().unwrap());

    // On: the stage backfills photos the earlier run skipped, concurrent photos still cluster.
    f.fake.gate.store(true, Ordering::SeqCst);
    let on = finish(&service, &root).await;
    assert_eq!(on.failed, 0);
    assert_eq!(*f.fake.detections.lock().unwrap(), 5);
    assert_eq!(f.service.list_clusters(0, 10).unwrap().total, 2);
    assert_eq!(f.partition().iter().map(Vec::len).sum::<usize>(), 6);

    // A rerun detects nothing again.
    finish(&service, &root).await;
    assert_eq!(*f.fake.detections.lock().unwrap(), 5);

    // An unavailable worker is reported once and the photos are not failed.
    std::fs::write(album.join("new.jpg"), solid(1, 3)).unwrap();
    f.fake.unavailable.store(true, Ordering::SeqCst);
    let blocked = finish(&service, &root).await;
    assert_eq!(blocked.failed, 0);
    assert_eq!(blocked.unavailable_stages.len(), 1);
    assert_eq!(
        blocked.unavailable_stages[0].reason,
        UnavailableReason::FacesUnavailable
    );
}

mod component {
    use fm_semantic_components::{
        FaceModelFile, FaceModelRole, FacePack, FacePackId, FacesComponent, LicenceAcceptanceInput,
        SemanticDataRoot,
    };
    use sha2::{Digest, Sha256};

    use super::super::component::{FaceModelDownloader, download_and_install, status_dto};
    use super::*;

    struct Canned(Mutex<u32>);

    #[async_trait]
    impl FaceModelDownloader for Canned {
        async fn download(&self, file: &FaceModelFile, _limit: u64) -> Result<Vec<u8>, String> {
            *self.0.lock().unwrap() += 1;
            Ok(match file.role {
                FaceModelRole::Detector => b"detector".to_vec(),
                FaceModelRole::Recogniser => b"recogniser".to_vec(),
            })
        }
    }

    fn leak(bytes: &[u8]) -> &'static str {
        let digest = Sha256::digest(bytes);
        Box::leak(
            digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
                .into_boxed_str(),
        )
    }

    fn component(dir: &tempfile::TempDir) -> FacesComponent {
        let root = SemanticDataRoot::new(dir.path().canonicalize().unwrap());
        root.initialize().unwrap();
        let mut pack = *FacePack::get(FacePackId::Default);
        pack.detector.sha256 = Some(leak(b"detector"));
        pack.detector.size_bytes = b"detector".len() as u64;
        pack.recogniser.sha256 = Some(leak(b"recogniser"));
        pack.recogniser.size_bytes = b"recogniser".len() as u64;
        FacesComponent::new(&root).with_catalog(vec![pack])
    }

    #[tokio::test]
    async fn the_download_happens_only_after_opt_in_is_verified_and_skips_what_is_installed() {
        let dir = tempfile::tempdir().unwrap();
        let component = component(&dir);
        let downloader = Canned(Mutex::new(0));
        assert!(
            download_and_install(&component, &downloader).await.is_err(),
            "not turned on"
        );
        assert_eq!(*downloader.0.lock().unwrap(), 0, "nothing was downloaded");
        component.enable(FacePackId::Default, None).unwrap();
        let models = download_and_install(&component, &downloader).await.unwrap();
        assert!(models.detector.exists() && models.recogniser.exists());
        assert_eq!(*downloader.0.lock().unwrap(), 2);
        download_and_install(&component, &downloader).await.unwrap();
        assert_eq!(*downloader.0.lock().unwrap(), 2, "verified files are kept");
        let status = status_dto(&component, component.status().unwrap(), false, 0);
        assert_eq!(status.installed, status.enabled);
        assert!(status.packs[0].installable);
    }

    #[test]
    fn the_status_lists_licences_and_an_unpinned_catalogue_is_not_installable() {
        let dir = tempfile::tempdir().unwrap();
        let root = SemanticDataRoot::new(dir.path().canonicalize().unwrap());
        root.initialize().unwrap();
        let unpinned: Vec<FacePack> = FacePackId::ALL
            .iter()
            .map(|id| {
                let mut pack = *FacePack::get(*id);
                pack.detector.sha256 = None;
                pack
            })
            .collect();
        let component = FacesComponent::new(&root).with_catalog(unpinned);
        component
            .enable(
                FacePackId::HigherAccuracy,
                Some(LicenceAcceptanceInput {
                    user: "anna",
                    at_ms: 3,
                }),
            )
            .unwrap();
        let status = status_dto(&component, component.status().unwrap(), false, 0);
        assert_eq!(status.packs.len(), 2);
        assert!(
            status
                .packs
                .iter()
                .all(|pack| !pack.installable && pack.files.len() == 2)
        );
        assert!(status.packs[1].requires_licence_acceptance);
        assert!(status.packs[1].files[0].licence.non_commercial);
        assert_eq!(status.licence_acceptances.len(), 1);
        assert_eq!(status.licence_acceptances[0].user, "anna");
    }

    #[test]
    fn the_shipped_catalogue_is_pinned_and_installable() {
        let dir = tempfile::tempdir().unwrap();
        let root = SemanticDataRoot::new(dir.path().canonicalize().unwrap());
        root.initialize().unwrap();
        let component = FacesComponent::new(&root);
        let status = status_dto(&component, component.status().unwrap(), false, 0);
        assert!(status.packs.iter().all(|pack| pack.installable));
    }
}
