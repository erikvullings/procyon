//! The `writeBackPhotoAnnotations` operation (task 0428).
//!
//! One plan item per photo. Each item re-reads its target when it runs and merges with
//! [`fm_metadata::merge_xmp`], which only adds what is missing, so a sidecar another tool changed
//! since the preview is merged, not overwritten. A sidecar that changes between the read and the
//! write is read and merged again (up to three times). Files are replaced through a private
//! sibling temporary file and an atomic commit, a new sidecar is created without overwriting
//! anything, and an optional `.orig` copy of what was replaced makes the write undoable (the
//! same primitives as the image metadata editor, task 0274).
//!
//! After a photo is written the operation tells the [`FileChangeHub`] so the photo index records
//! the fields as written and takes over the new change keys: the next scan does not see the
//! written file as a foreign change.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use fm_domain::{EntryKind, EntrySummary, Location};
use fm_metadata::{
    ImageEditError, XmpAdditions, XmpField, XmpWriteError, merge_jpeg_xmp, merge_xmp,
};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationEntryError,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan, codes,
};
use fm_transport_dto::{PhotoWriteBackTargetDto, StartOperationRequestDto};
use fm_vfs::{
    EntryRef, FileSystemProvider, ItemDescriptionSupport, ProviderCapabilities, ProviderRegistry,
    RemoveOptions, VfsError,
};
use tokio_util::sync::CancellationToken;

use super::scan::match_photos;
use super::write_back::{MAX_PHOTOS, is_raw_name, xmp_additions};
use crate::error::ApplicationError;
use crate::media::image_metadata_edit::{
    entry_of, read_all, replace_content, write_backup, write_new,
};
use crate::operations::file_changes::{AnnotationsWritten, FileChange, FileChangeHub};
use crate::operations::operation_planner::fingerprint;
use crate::rejection::{Rejection, reason};

/// Largest photo rewritten in memory (as for the image metadata editor).
const MAX_EMBEDDED_BYTES: u64 = 256 * 1024 * 1024;
/// Times a sidecar is read and merged again when it changes under the write.
const MAX_ATTEMPTS: usize = 3;

struct Job {
    sidecar: Option<Location>,
    additions: XmpAdditions,
}

enum Effect {
    Created(Location),
    Edited {
        location: Location,
        backup: Option<Location>,
    },
    /// A provider property was set: nothing to put back (the previous value was empty).
    Property,
}

struct WriteBackExecutor {
    providers: ProviderRegistry,
    hub: Arc<FileChangeHub>,
    target: PhotoWriteBackTargetDto,
    keep_backup: bool,
    jobs: HashMap<String, Job>,
    sources: Vec<Location>,
    effects: Mutex<Vec<Effect>>,
    /// Private temporary file of the item being written, removed on cancellation or failure.
    temporary: Mutex<Option<Location>>,
}

/// Builds the executor for a validated `writeBackPhotoAnnotations` request.
pub(crate) fn plan_write_back(
    providers: &ProviderRegistry,
    hub: &Arc<FileChangeHub>,
    request: &StartOperationRequestDto,
) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
    let payload = request.photo_write_back.as_ref().ok_or_else(|| {
        ApplicationError::InvalidRequest("writeBackPhotoAnnotations requires photoWriteBack".into())
    })?;
    if request.sources.is_empty()
        || request.sources.len() > MAX_PHOTOS
        || request.sources.len() != payload.items.len()
    {
        return Err(ApplicationError::from(
            Rejection::new(
                reason::SELECTION_SIZE,
                format!("writeBackPhotoAnnotations needs between 1 and {MAX_PHOTOS} photos, one item each"),
            )
            .with("max", MAX_PHOTOS),
        ));
    }
    let mut jobs = HashMap::new();
    let mut sources = Vec::with_capacity(request.sources.len());
    for (source, item) in request.sources.iter().zip(&payload.items) {
        let location: Location = source.clone().into();
        let photo: Location = item.photo.clone().into();
        if photo != location {
            return Err(ApplicationError::InvalidRequest(
                "photoWriteBack items must follow the order of sources".into(),
            ));
        }
        providers
            .resolve(&location)?
            .capabilities_for(&location)?
            .require(ProviderCapabilities::WRITE)?;
        let sidecar: Option<Location> = item.sidecar.clone().map(Into::into);
        if payload.target == PhotoWriteBackTargetDto::Sidecar && sidecar.is_none() {
            return Err(ApplicationError::InvalidRequest(
                "a sidecar write needs the sidecar location of every photo".into(),
            ));
        }
        jobs.insert(
            location.uri.clone(),
            Job {
                sidecar,
                additions: xmp_additions(&item.additions),
            },
        );
        sources.push(location);
    }
    Ok(Arc::new(WriteBackExecutor {
        providers: providers.clone(),
        hub: Arc::clone(hub),
        target: payload.target,
        keep_backup: payload.keep_backup,
        jobs,
        sources,
        effects: Mutex::new(Vec::new()),
        temporary: Mutex::new(None),
    }))
}

fn failed(error: impl std::fmt::Display) -> ExecutionError {
    ExecutionError::Failed(error.to_string())
}

const fn field_name(field: XmpField) -> &'static str {
    match field {
        XmpField::Description => "description",
        XmpField::Tags => "tag",
        XmpField::HierarchicalTags => "hierarchical_tag",
        XmpField::Persons => "person",
        XmpField::Regions => "face",
    }
}

fn warning(
    item: &PlanItem,
    code: &'static str,
    message: impl Into<String>,
    detail: Option<String>,
) -> ExecutionOutcome {
    let name = item.entry.location.name().unwrap_or_default();
    let mut entry = OperationEntryError::new(item.entry.clone(), message)
        .with_code(code)
        .with_param("name", name);
    if let Some(detail) = detail {
        entry = entry.with_param("detail", detail);
    }
    ExecutionOutcome::CompletedWithWarnings(vec![entry])
}

async fn inspect_optional(
    provider: &Arc<dyn FileSystemProvider>,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<Option<EntrySummary>, ExecutionError> {
    match provider
        .inspect(&entry_of(location), cancellation.clone())
        .await
    {
        Ok(summary) => Ok(Some(summary)),
        Err(VfsError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

impl WriteBackExecutor {
    fn effect(&self, effect: Effect) {
        self.effects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(effect);
    }

    /// Tells the index what was written and the change keys the files now have.
    async fn publish(
        &self,
        photo: &Location,
        fields: &[XmpField],
        cancellation: &CancellationToken,
    ) {
        let keys = current_keys(&self.providers, photo, cancellation).await;
        let Some((photo_key, sidecar, sidecar_key)) = keys else {
            return;
        };
        self.hub
            .publish(&[FileChange::AnnotationsWritten(AnnotationsWritten {
                photo: photo.clone(),
                photo_key,
                sidecar,
                sidecar_key,
                fields: fields.iter().map(|f| field_name(*f).to_owned()).collect(),
                target: super::write_back::target_name(self.target).to_owned(),
            })])
            .await;
    }

    async fn write_sidecar(
        &self,
        item: &PlanItem,
        job: &Job,
        progress: &dyn OperationProgressReporter,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let Some(sidecar) = &job.sidecar else {
            return Err(failed("no sidecar location"));
        };
        let provider = self.providers.resolve(sidecar)?;
        for _ in 0..MAX_ATTEMPTS {
            let before = inspect_optional(&provider, sidecar, cancellation).await?;
            let existing = match &before {
                Some(summary) if summary.kind != EntryKind::File => {
                    return Ok(warning(
                        item,
                        codes::entry_error::PHOTO_SIDECAR_UNUSABLE,
                        "The sidecar is not a file.",
                        None,
                    ));
                }
                Some(summary) if summary.size.unwrap_or(0) > fm_metadata::MAX_XMP_BYTES as u64 => {
                    return Ok(warning(
                        item,
                        codes::entry_error::PHOTO_SIDECAR_UNUSABLE,
                        "The sidecar is too large to merge safely.",
                        None,
                    ));
                }
                Some(_) => Some(read_all(&provider, &entry_of(sidecar), cancellation).await?),
                None => None,
            };
            let merge = match merge_xmp(existing.as_deref(), &job.additions) {
                Ok(merge) => merge,
                Err(error @ XmpWriteError::Existing(_)) => {
                    return Ok(warning(
                        item,
                        codes::entry_error::PHOTO_SIDECAR_UNUSABLE,
                        "The existing sidecar is not valid XMP and was left alone.",
                        Some(error.to_string()),
                    ));
                }
                Err(error) => return Err(failed(error)),
            };
            if !merge.changed() {
                progress.report_bytes(item.bytes);
                return Ok(ExecutionOutcome::Completed);
            }
            match (&before, &existing) {
                (None, _) => {
                    match write_new(&provider, sidecar, &merge.bytes, cancellation).await {
                        Ok(()) => self.effect(Effect::Created(sidecar.clone())),
                        // Created by someone else in the meantime: read and merge it.
                        Err(ExecutionError::Provider(VfsError::AlreadyExists { .. })) => continue,
                        Err(error) => return Err(error),
                    }
                }
                (Some(summary), Some(original)) => {
                    let now = inspect_optional(&provider, sidecar, cancellation).await?;
                    let unchanged = now.as_ref().is_some_and(|now| {
                        now.size == summary.size && now.modified_at == summary.modified_at
                    });
                    if !unchanged {
                        continue;
                    }
                    let backup = if self.keep_backup {
                        Some(write_backup(&provider, sidecar, original, cancellation).await?)
                    } else {
                        None
                    };
                    let entry = entry_of(sidecar);
                    if let Err(error) = replace_content(
                        &provider,
                        &entry,
                        &merge.bytes,
                        &self.temporary,
                        cancellation,
                    )
                    .await
                    {
                        discard(&provider, backup.as_ref()).await;
                        return Err(error);
                    }
                    self.effect(Effect::Edited {
                        location: sidecar.clone(),
                        backup,
                    });
                }
                (Some(_), None) => return Err(failed("the sidecar was not read")),
            }
            progress.report_bytes(item.bytes);
            self.publish(&item.entry.location, &merge.added, cancellation)
                .await;
            return Ok(ExecutionOutcome::Completed);
        }
        Ok(warning(
            item,
            codes::entry_error::PHOTO_SIDECAR_BUSY,
            "The sidecar kept changing while it was merged and was left alone.",
            None,
        ))
    }

    async fn write_embedded(
        &self,
        item: &PlanItem,
        job: &Job,
        progress: &dyn OperationProgressReporter,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let photo = &item.entry.location;
        let unsupported = |item: &PlanItem| {
            warning(
                item,
                codes::entry_error::PHOTO_WRITE_BACK_FORMAT_UNSUPPORTED,
                "Embedded XMP is only written into JPEG files, never RAW.",
                None,
            )
        };
        if is_raw_name(&photo.name().unwrap_or_default()) {
            return Ok(unsupported(item));
        }
        let provider = self.providers.resolve(photo)?;
        let size = provider
            .file_size(&item.entry, cancellation.clone())
            .await?;
        if size > MAX_EMBEDDED_BYTES {
            return Err(ExecutionError::from(codes_too_large(size)));
        }
        let original = read_all(&provider, &item.entry, cancellation).await?;
        let additions = job.additions.clone();
        let source = original.clone();
        let merged = tokio::task::spawn_blocking(move || merge_jpeg_xmp(&source, &additions))
            .await
            .map_err(failed)?;
        let (bytes, merge) = match merged {
            Ok(merged) => merged,
            Err(ImageEditError::UnsupportedFormat) => return Ok(unsupported(item)),
            Err(error @ (ImageEditError::Malformed(_) | ImageEditError::Writer(_))) => {
                return Ok(warning(
                    item,
                    codes::entry_error::PHOTO_SIDECAR_UNUSABLE,
                    "The embedded XMP cannot be merged safely; the file was left alone.",
                    Some(error.to_string()),
                ));
            }
            Err(error) => return Err(failed(error)),
        };
        if !merge.changed() {
            progress.report_bytes(size);
            return Ok(ExecutionOutcome::Completed);
        }
        let backup = if self.keep_backup {
            Some(write_backup(&provider, photo, &original, cancellation).await?)
        } else {
            None
        };
        if let Err(error) = replace_content(
            &provider,
            &item.entry,
            &bytes,
            &self.temporary,
            cancellation,
        )
        .await
        {
            discard(&provider, backup.as_ref()).await;
            return Err(error);
        }
        self.effect(Effect::Edited {
            location: photo.clone(),
            backup,
        });
        progress.report_bytes(size);
        self.publish(photo, &merge.added, cancellation).await;
        Ok(ExecutionOutcome::Completed)
    }

    async fn write_description(
        &self,
        item: &PlanItem,
        job: &Job,
        progress: &dyn OperationProgressReporter,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let photo = &item.entry.location;
        let Some(description) = job.additions.description.as_deref() else {
            return Ok(ExecutionOutcome::Completed);
        };
        let provider = self.providers.resolve(photo)?;
        let supported = provider
            .item_description_support(photo, cancellation.clone())
            .await;
        if !matches!(supported, Ok(ItemDescriptionSupport::Supported)) {
            return Ok(warning(
                item,
                codes::entry_error::PHOTO_DESCRIPTION_UNSUPPORTED,
                "This account cannot store a description on the item.",
                None,
            ));
        }
        match provider
            .set_item_description(&item.entry, description, cancellation.clone())
            .await
        {
            Ok(true) => {
                self.effect(Effect::Property);
                progress.report_bytes(item.bytes);
                self.publish(photo, &[XmpField::Description], cancellation)
                    .await;
                Ok(ExecutionOutcome::Completed)
            }
            Ok(false) => {
                progress.report_bytes(item.bytes);
                Ok(ExecutionOutcome::Completed)
            }
            Err(VfsError::UnsupportedCapability { .. }) => Ok(warning(
                item,
                codes::entry_error::PHOTO_DESCRIPTION_UNSUPPORTED,
                "This account cannot store a description on the item.",
                None,
            )),
            Err(error) => Err(error.into()),
        }
    }
}

fn codes_too_large(size: u64) -> fm_operations::CodedFailure {
    fm_operations::CodedFailure::new(
        codes::failure::IMAGE_TOO_LARGE,
        format!("the image is too large to edit ({size} bytes; limit {MAX_EMBEDDED_BYTES})"),
    )
    .with_param("sizeBytes", size)
    .with_param("limitBytes", MAX_EMBEDDED_BYTES)
}

async fn discard(provider: &Arc<dyn FileSystemProvider>, backup: Option<&Location>) {
    if let Some(backup) = backup {
        // The original is intact; the unused backup would only be clutter.
        let _ = provider
            .remove(
                &entry_of(backup),
                RemoveOptions {
                    recursive: false,
                    use_trash: false,
                },
                CancellationToken::new(),
            )
            .await;
    }
}

/// The change keys the scan would give the photo and its sidecar now, and the sidecar found.
pub(super) async fn current_keys(
    providers: &ProviderRegistry,
    photo: &Location,
    cancellation: &CancellationToken,
) -> Option<(String, Option<Location>, Option<String>)> {
    let folder = photo.parent().ok().flatten()?;
    let listing = super::job::list_folder(providers, &folder, cancellation)
        .await
        .ok()
        .flatten()?;
    let listed = match_photos(&listing.entries, &listing.revisions)
        .into_iter()
        .find(|listed| listed.location == *photo)?;
    Some((listed.key.photo, listed.sidecar, listed.key.sidecar))
}

#[async_trait]
impl OperationExecutor for WriteBackExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::with_capacity(self.sources.len());
        for location in &self.sources {
            let provider = self.providers.resolve(location)?;
            let summary = provider
                .inspect(&entry_of(location), cancellation.clone())
                .await?;
            if summary.kind != EntryKind::File {
                return Err(failed(format!("{} is not a regular file", summary.name)));
            }
            items.push(PlanItem::new(
                EntryRef {
                    id: summary.id,
                    location: summary.location,
                },
                summary.size.unwrap_or(0),
            ));
        }
        Ok(OperationPlan::new(items))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let job = self
            .jobs
            .get(&item.entry.location.uri)
            .ok_or_else(|| failed("the photo is not part of this write-back"))?;
        match self.target {
            PhotoWriteBackTargetDto::Sidecar => {
                self.write_sidecar(item, job, progress, cancellation).await
            }
            PhotoWriteBackTargetDto::Embedded => {
                self.write_embedded(item, job, progress, cancellation).await
            }
            PhotoWriteBackTargetDto::ProviderDescription => {
                self.write_description(item, job, progress, cancellation)
                    .await
            }
        }
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        let temporary = self
            .temporary
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(temporary) = temporary
            && let Ok(provider) = self.providers.resolve(&temporary)
        {
            let _ = provider
                .discard_copy(&temporary, CancellationToken::new())
                .await;
        }
        Ok(())
    }

    async fn undo_evidence(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        let mut created: Vec<Location> = Vec::new();
        let mut edited: Vec<(Location, Option<Location>)> = Vec::new();
        let mut property = false;
        for effect in self
            .effects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            match effect {
                Effect::Created(location) => created.push(location.clone()),
                Effect::Edited { location, backup } => {
                    edited.push((location.clone(), backup.clone()));
                }
                Effect::Property => property = true,
            }
        }
        if created.is_empty() && edited.is_empty() && !property {
            return Ok(OperationUndo::unavailable(
                codes::undo::NOTHING_TO_UNDO,
                "No file was changed.",
            ));
        }
        if property {
            return Ok(OperationUndo::unavailable(
                codes::undo::REPLACED_EXISTING,
                "A description stored with the provider cannot be put back.",
            ));
        }
        let mut actions = Vec::new();
        if !created.is_empty() {
            let mut entries = Vec::with_capacity(created.len());
            for location in &created {
                let provider = self.providers.resolve(location)?;
                entries.push(fingerprint(&provider, location, cancellation).await?);
            }
            actions.push(UndoAction::RemoveCreated { entries });
        }
        for (location, backup) in edited {
            let Some(backup) = backup else {
                return Ok(OperationUndo::unavailable(
                    codes::undo::BACKUP_REQUIRED,
                    "Undo needs the backup copy; run the write with \"keep original\" enabled.",
                ));
            };
            let provider = self.providers.resolve(&location)?;
            actions.push(UndoAction::RestoreContent {
                current: fingerprint(&provider, &location, cancellation).await?,
                backup,
            });
        }
        Ok(OperationUndo::available(UndoPlan { actions }))
    }
}
