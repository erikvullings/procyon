//! The photo index follows what Procyon does to photos (task 0432).
//!
//! A completed delete removes a photo's rows and queues its vector for deletion; a move or rename
//! re-keys the entry, keeping annotations, finished stages and the vector; a copy changes
//! nothing here (the next scan indexes the new photo, importing its copied sidecar).
//!
//! The operations layer offers [`FileChange`]s through a hub; [`PhotoIndexFollower`] is the sink
//! that applies them. It never depends on the service that hosts it: it holds the lazily composed
//! capability, and the semantic components only to learn where the index lives.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use fm_knowledge::semantic_components::SemanticComponentService;

use super::capability::PhotoComposition;
use super::model::{PhotoChangeKey, PhotoField};
use super::store::{PHOTO_INDEX_DIRECTORY, PhotoAnnotationStore, PhotoStoreError};
use crate::operations::file_changes::{FileChange, FileChangeSink};

/// What applying changes did to the index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Applied {
    /// Photos whose rows (and vectors) were removed.
    pub removed: usize,
    /// Photos re-keyed to a new location.
    pub relocated: usize,
}

/// Applies `changes` to the index, in order. Idempotent: changes for photos the index does not
/// hold do nothing. The vector deletions this queues are sent by the caller (or, failing that,
/// by the next job).
///
/// # Errors
///
/// The first database failure; changes before it stay applied.
pub(crate) fn apply_changes(
    store: &PhotoAnnotationStore,
    changes: &[FileChange],
) -> Result<Applied, PhotoStoreError> {
    let mut applied = Applied::default();
    for change in changes {
        match change {
            FileChange::Removed(location) => {
                applied.removed += store.forget(location)?.len();
            }
            FileChange::Relocated { from, to } => {
                applied.relocated += store.relocate(from, to)?.len();
            }
            FileChange::AnnotationsWritten(written) => {
                let fields: Vec<PhotoField> = written
                    .fields
                    .iter()
                    .filter_map(|field| PhotoField::parse(field))
                    .collect();
                let key = PhotoChangeKey {
                    photo: written.photo_key.clone(),
                    sidecar: written.sidecar_key.clone(),
                };
                let at_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| {
                        i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
                    });
                store.record_written(
                    &written.photo,
                    &key,
                    written.sidecar.as_ref(),
                    &fields,
                    &written.target,
                    at_ms,
                )?;
            }
        }
    }
    Ok(applied)
}

/// Where the photo index lives: the host's explicit root, else the semantic components' data root.
pub(crate) async fn resolve_data_root(
    explicit: Option<&Path>,
    components: &SemanticComponentService,
) -> Option<PathBuf> {
    match explicit {
        Some(root) => Some(root.to_path_buf()),
        None => components
            .status()
            .await
            .ok()
            .and_then(|status| status.data_root().map(Path::to_path_buf)),
    }
}

/// Keeps the photo index in step with completed operations.
pub(crate) struct PhotoIndexFollower {
    composition: Arc<PhotoComposition>,
    components: Arc<SemanticComponentService>,
    explicit_root: Option<PathBuf>,
}

impl PhotoIndexFollower {
    pub(crate) fn new(
        composition: Arc<PhotoComposition>,
        components: Arc<SemanticComponentService>,
        explicit_root: Option<PathBuf>,
    ) -> Self {
        Self {
            composition,
            components,
            explicit_root,
        }
    }
}

#[async_trait]
impl FileChangeSink for PhotoIndexFollower {
    async fn apply(&self, changes: &[FileChange]) {
        // With a composed capability the vectors can be deleted right away; without one the
        // index (when it exists) is still updated and the queued deletions wait for the next job.
        if let Some(capability) = self.composition.current().await {
            match apply_changes(&capability.store, changes) {
                Ok(applied) if applied.removed + applied.relocated > 0 => {
                    if let Err(error) = capability.vectors.drain_vector_deletes().await {
                        tracing::warn!(%error, "photo vector cleanup after an operation failed");
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(%error, "the photo index could not follow an operation");
                }
            }
            return;
        }
        let Some(root) = resolve_data_root(self.explicit_root.as_deref(), &self.components).await
        else {
            return;
        };
        if !root.join(PHOTO_INDEX_DIRECTORY).exists() {
            return;
        }
        let result = PhotoAnnotationStore::open(&root)
            .and_then(|store| apply_changes(&store, changes).map(|_| ()));
        if let Err(error) = result {
            tracing::warn!(%error, "the photo index could not follow an operation");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fm_domain::Location;
    use fm_transport_dto::{
        OperationConflictPolicyDto, OperationKindDto, OperationStateDto, RuntimeKindDto,
        StartOperationRequestDto,
    };

    use super::*;
    use crate::FileManagerService;
    use crate::photos::model::PhotoChangeKey;
    use crate::photos::test_support::local;

    struct Setup {
        dir: tempfile::TempDir,
        service: FileManagerService,
        store: PhotoAnnotationStore,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("semantic-data");
        let service = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            dir.path().join("workspaces"),
            dir.path().join("settings"),
        )
        .with_photo_data_root(data.clone());
        std::fs::create_dir_all(dir.path().join("album")).unwrap();
        std::fs::create_dir_all(dir.path().join("other")).unwrap();
        Setup {
            store: PhotoAnnotationStore::open(&data).unwrap(),
            dir,
            service,
        }
    }

    impl Setup {
        fn path(&self, folder: &str, name: &str) -> std::path::PathBuf {
            self.dir.path().join(folder).join(name)
        }

        fn photo(&self, name: &str) -> Location {
            let path = self.path("album", name);
            std::fs::write(&path, name).unwrap();
            std::fs::write(self.path("album", &format!("{name}.xmp")), "x").unwrap();
            let location = local(&path);
            let folder = location.parent().unwrap().unwrap();
            self.store
                .observe(
                    &location,
                    &folder,
                    &PhotoChangeKey {
                        photo: "p".into(),
                        sidecar: None,
                    },
                    None,
                )
                .unwrap();
            location
        }

        async fn run(&self, kind: OperationKindDto, source: &str, destination: Option<&str>) {
            let location = |path: std::path::PathBuf| local(&path).into();
            let started = self
                .service
                .start_operation(
                    StartOperationRequestDto {
                        operation_type: kind,
                        sources: vec![location(self.path("album", source))],
                        destination: destination.map(|name| location(self.dir.path().join(name))),
                        destinations: Vec::new(),
                        conflict_policy: OperationConflictPolicyDto::Ask,
                        name: None,
                        archive_format: None,
                        archive_compression_level: None,
                        archive_options: None,
                        create_intermediate_directories: false,
                        initial_content: None,
                        source_url: None,
                        skip_space_check: false,
                        image_metadata_edit: None,
                        photo_write_back: None,
                        photo_culling: None,
                        attribute_change: None,
                        split_file: None,
                        geo_transform: None,
                        image_transform: None,
                        pdf_edit: None,
                        audio_tag_edit: None,
                        comic_compression: None,
                        git_commit: None,
                        symlink_policy: Default::default(),
                        permanent_delete_confirmed: true,
                        override_read_only: false,
                        link: None,
                        verify_transfer: false,
                        keep_modified_times: None,
                        keep_windows_metadata: None,
                        allow_partial: false,
                    },
                    None,
                )
                .unwrap();
            for _ in 0..500 {
                if self.service.get_operation(started.id.into()).unwrap().state
                    == OperationStateDto::Completed
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("the operation did not complete");
        }

        /// The follower runs after the operation is final: wait for the index to show it.
        async fn until(&self, condition: impl Fn(&PhotoAnnotationStore) -> bool) {
            for _ in 0..500 {
                if condition(&self.store) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("the index did not follow the operation");
        }
    }

    #[tokio::test]
    async fn a_delete_removes_the_photo_and_queues_its_vector_without_a_scan() {
        let s = setup();
        let photo = s.photo("a.jpg");
        let id = s.store.begin_vector(&photo).unwrap();

        s.run(OperationKindDto::Delete, "a.jpg", None).await;

        s.until(|store| store.record(&photo).unwrap().is_none())
            .await;
        assert_eq!(s.store.pending_vector_deletes(10).unwrap(), [id]);
        assert!(
            !s.path("album", "a.jpg.xmp").exists(),
            "the sidecar went too"
        );
    }

    #[tokio::test]
    async fn a_move_re_keys_the_entry_and_undo_re_keys_it_back_keeping_the_vector() {
        let s = setup();
        let photo = s.photo("a.jpg");
        s.store.mark_stage_done(&photo, "image-embedding").unwrap();
        let id = s.store.begin_vector(&photo).unwrap();
        let moved = local(&s.path("other", "a.jpg"));

        s.run(OperationKindDto::Move, "a.jpg", Some("other")).await;

        s.until(|store| store.record(&moved).unwrap().is_some())
            .await;
        assert!(s.store.record(&photo).unwrap().is_none());
        assert!(s.store.is_stage_done(&moved, "image-embedding").unwrap());
        assert_eq!(s.store.begin_vector(&moved).unwrap(), id);
        assert!(s.store.pending_vector_deletes(10).unwrap().is_empty());
        assert!(s.path("other", "a.jpg.xmp").exists());

        let history = s.service.list_operations();
        let original = history
            .iter()
            .find(|operation| operation.operation_type == OperationKindDto::Move)
            .unwrap();
        s.service.undo_operation(original.id.into()).unwrap();

        s.until(|store| store.record(&photo).unwrap().is_some())
            .await;
        assert!(s.store.record(&moved).unwrap().is_none());
        assert_eq!(s.store.begin_vector(&photo).unwrap(), id);
    }

    #[tokio::test]
    async fn without_an_index_nothing_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("semantic-data");
        let service = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            dir.path().join("workspaces"),
            dir.path().join("settings"),
        )
        .with_photo_data_root(data.clone());
        std::fs::write(dir.path().join("a.jpg"), "x").unwrap();
        let started = service
            .start_operation(
                StartOperationRequestDto {
                    operation_type: OperationKindDto::Delete,
                    sources: vec![local(&dir.path().join("a.jpg")).into()],
                    destination: None,
                    destinations: Vec::new(),
                    conflict_policy: OperationConflictPolicyDto::Ask,
                    name: None,
                    archive_format: None,
                    archive_compression_level: None,
                    archive_options: None,
                    create_intermediate_directories: false,
                    initial_content: None,
                    source_url: None,
                    skip_space_check: false,
                    image_metadata_edit: None,
                    photo_write_back: None,
                    photo_culling: None,
                    attribute_change: None,
                    split_file: None,
                    geo_transform: None,
                    image_transform: None,
                    pdf_edit: None,
                    audio_tag_edit: None,
                    comic_compression: None,
                    git_commit: None,
                    symlink_policy: Default::default(),
                    permanent_delete_confirmed: true,
                    override_read_only: false,
                    link: None,
                    verify_transfer: false,
                    keep_modified_times: None,
                    keep_windows_metadata: None,
                    allow_partial: false,
                },
                None,
            )
            .unwrap();
        while service.get_operation(started.id.into()).unwrap().state
            != OperationStateDto::Completed
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(!data.exists());
    }
}
