//! The `cullPhotos` operation (task 0518): one plan item per photo.
//!
//! JPEG files get the values in their own XMP packet, and every existing sidecar of a photo is
//! kept in step. Other formats (RAW, HEIC, ...) are never rewritten: their values go into a
//! sidecar, `photo.xmp` for RAW as Lightroom names it. Each file is merged property by property,
//! so whatever else it holds stays. All documents of a photo are prepared before the first is
//! written: a damaged one leaves the photo untouched.
//!
//! Undo puts the previous values back, and only while the file still holds the written ones.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use async_trait::async_trait;
use fm_domain::{EntryKind, Location};
use fm_metadata::{
    CullingEdit, CullingProperty, CullingValues, ImageEditError, MAX_XMP_BYTES, XmpWriteError,
    read_culling_xmp, read_embedded_culling, write_culling_jpeg, write_culling_xmp,
};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationEntryError,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan, codes,
};
use fm_transport_dto::{PhotoCullingChangeDto, StartOperationRequestDto};
use fm_vfs::{
    EntryRef, FileSystemProvider, ProviderCapabilities, ProviderRegistry, RemoveOptions, VfsError,
};
use tokio_util::sync::CancellationToken;

use super::culling::{Sidecars, apply, edit_for, interpret, merge_below, stem_of};
use super::scan::is_photo_name;
use super::stage::{EMBEDDED_XMP_HEADER_BYTES, read_bounded};
use super::write_back::{is_embeddable_name, is_raw_name};
use super::write_back_executor::current_keys;
use crate::error::ApplicationError;
use crate::media::image_metadata_edit::{entry_of, read_all, replace_content, write_new};
use crate::operations::file_changes::{AnnotationsWritten, FileChange, FileChangeHub};
use crate::rejection::{Rejection, reason};

const MAX_PHOTOS: usize = 5_000;
/// Largest JPEG rewritten in memory.
const MAX_IMAGE_BYTES: u64 = 256 * 1024 * 1024;

/// Two culling operations may touch one file (quick key presses, a shared sidecar); each one reads,
/// merges and writes while holding this.
static WRITES: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(tokio::sync::Mutex::default);

type Properties = Vec<(String, Option<String>)>;

/// One rewritten file.
#[derive(Debug, Clone)]
struct Effect {
    location: Location,
    written: Properties,
    previous: Properties,
    created: bool,
}

/// One file to write.
struct Write {
    location: Location,
    bytes: Vec<u8>,
    effect: Effect,
}

struct CullingExecutor {
    providers: ProviderRegistry,
    hub: Arc<FileChangeHub>,
    change: PhotoCullingChangeDto,
    sources: Vec<Location>,
    effects: Mutex<Vec<Effect>>,
    temporary: Mutex<Option<Location>>,
}

/// Builds the executor for a validated `cullPhotos` request.
pub(crate) fn plan_culling(
    providers: &ProviderRegistry,
    hub: &Arc<FileChangeHub>,
    request: &StartOperationRequestDto,
) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
    let change = request.photo_culling.clone().ok_or_else(|| {
        ApplicationError::InvalidRequest("cullPhotos requires photoCulling".into())
    })?;
    if change.rating.is_some_and(|rating| rating > 5) || change == PhotoCullingChangeDto::default()
    {
        return Err(ApplicationError::InvalidRequest(
            "photoCulling needs a rating of 0-5, a flag or a label".into(),
        ));
    }
    if request.sources.is_empty() || request.sources.len() > MAX_PHOTOS {
        return Err(ApplicationError::from(
            Rejection::new(
                reason::SELECTION_SIZE,
                format!("cullPhotos needs between 1 and {MAX_PHOTOS} photos"),
            )
            .with("max", MAX_PHOTOS),
        ));
    }
    let mut sources = Vec::with_capacity(request.sources.len());
    for source in &request.sources {
        let location: Location = source.clone().into();
        providers
            .resolve(&location)?
            .capabilities_for(&location)?
            .require(ProviderCapabilities::WRITE)?;
        sources.push(location);
    }
    Ok(Arc::new(CullingExecutor {
        providers: providers.clone(),
        hub: Arc::clone(hub),
        change,
        sources,
        effects: Mutex::new(Vec::new()),
        temporary: Mutex::new(None),
    }))
}

/// A rewritten file keeps its permissions and tags but not its modification time: backup and
/// sync quick-checks would otherwise skip it (culling often keeps the size).
async fn touch(
    provider: &Arc<dyn FileSystemProvider>,
    location: &Location,
    cancellation: &CancellationToken,
) {
    let now = chrono::Utc::now().timestamp();
    match provider
        .set_modified_time(&entry_of(location), now, cancellation.clone())
        .await
    {
        Ok(()) | Err(VfsError::UnsupportedCapability { .. }) => {}
        Err(error) => tracing::warn!(%error, "could not update a culled file's modification time"),
    }
}

fn failed(error: impl std::fmt::Display) -> ExecutionError {
    ExecutionError::Failed(error.to_string())
}

/// What `edit` replaces in a document holding `before`, as `(written, previous)`.
fn difference(before: &CullingValues, edit: &CullingEdit) -> (Properties, Properties) {
    edit.iter()
        .filter(|(property, value)| before.get(property) != value.as_ref())
        .map(|(property, value)| {
            let name = property.name().to_owned();
            (
                (name.clone(), value.clone()),
                (name, before.get(property).cloned()),
            )
        })
        .unzip()
}

fn to_edit(properties: &[(String, Option<String>)]) -> CullingEdit {
    properties
        .iter()
        .filter_map(|(name, value)| Some((CullingProperty::parse(name)?, value.clone())))
        .collect()
}

impl CullingExecutor {
    async fn read_sidecar(
        &self,
        sidecar: &Location,
        cancellation: &CancellationToken,
    ) -> Result<(Vec<u8>, CullingValues), Refusal> {
        let bytes = read_bounded(&self.providers, sidecar, MAX_XMP_BYTES + 1, cancellation)
            .await
            .map_err(|error| Refusal::Failed(failed(format!("{error:?}"))))?;
        let values =
            read_culling_xmp(&bytes).map_err(|error| Refusal::Sidecar(error.to_string()))?;
        Ok((bytes, values))
    }

    /// Everything to write for one photo; nothing is written here.
    async fn prepare(
        &self,
        photo: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Vec<Write>, Refusal> {
        let name = photo
            .name()
            .map_err(|error| Refusal::Failed(failed(error)))?;
        if !(is_photo_name(&name) || is_raw_name(&name)) {
            return Err(Refusal::Unsupported);
        }
        let provider = self.providers.resolve(photo).map_err(failed)?;
        let summary = provider
            .inspect(&entry_of(photo), cancellation.clone())
            .await
            .map_err(ExecutionError::from)?;
        if summary.kind != EntryKind::File {
            return Err(Refusal::Unsupported);
        }
        let mut listing = Sidecars::new(&self.providers);
        let sidecar_locations = listing
            .of(photo, cancellation)
            .await
            .map_err(|error| Refusal::Failed(failed(error)))?;
        let mut sidecars = Vec::with_capacity(sidecar_locations.len());
        let mut current = CullingValues::new();
        for location in sidecar_locations {
            let (bytes, values) = self.read_sidecar(&location, cancellation).await?;
            merge_below(&mut current, values.clone());
            sidecars.push((location, bytes, values));
        }
        let embeddable = is_embeddable_name(&name);
        let original = if embeddable {
            if summary.size.unwrap_or(0) > MAX_IMAGE_BYTES {
                return Err(Refusal::Image("the image is too large to edit".into()));
            }
            read_all(&provider, &entry_of(photo), cancellation).await?
        } else {
            read_bounded(
                &self.providers,
                photo,
                EMBEDDED_XMP_HEADER_BYTES,
                cancellation,
            )
            .await
            .map_err(|error| Refusal::Failed(failed(format!("{error:?}"))))?
        };
        let embedded = match read_embedded_culling(&original) {
            Ok(values) => values,
            Err(error) if embeddable => return Err(Refusal::Image(error.to_string())),
            Err(_) => CullingValues::new(),
        };
        merge_below(&mut current, embedded.clone());
        let locked = if embeddable {
            CullingValues::new()
        } else {
            embedded.clone()
        };
        let edit = edit_for(&self.change, &current, &locked);
        if edit.is_empty() {
            return Ok(Vec::new());
        }

        let mut writes = Vec::new();
        for (location, bytes, values) in &sidecars {
            let written = write_culling_xmp(Some(bytes), &edit).map_err(sidecar_refusal)?;
            if let Some(written) = written {
                writes.push(write_of(location, written, values, &edit, false));
            }
        }
        if embeddable {
            let jpeg = original;
            let edit_jpeg = edit.clone();
            let written =
                tokio::task::spawn_blocking(move || write_culling_jpeg(&jpeg, &edit_jpeg))
                    .await
                    .map_err(failed)?
                    .map_err(|error: ImageEditError| Refusal::Image(error.to_string()))?;
            if let Some(written) = written {
                writes.push(write_of(photo, written, &embedded, &edit, false));
            }
        } else if sidecars.is_empty() && interpret(&apply(&current, &edit)) != interpret(&current) {
            let parent = photo
                .parent()
                .map_err(|error| Refusal::Failed(failed(error)))?
                .ok_or(Refusal::Unsupported)?;
            let stem_named = is_raw_name(&name)
                && !listing
                    .shares_raw_stem(photo, cancellation)
                    .await
                    .map_err(|error| Refusal::Failed(failed(error)))?;
            let sidecar_name = if stem_named {
                format!("{}.xmp", stem_of(&name))
            } else {
                format!("{name}.xmp")
            };
            let location = parent
                .join(&sidecar_name)
                .map_err(|error| Refusal::Failed(failed(error)))?;
            if let Some(written) = write_culling_xmp(None, &edit).map_err(sidecar_refusal)? {
                listing.created(&location);
                writes.push(write_of(
                    &location,
                    written,
                    &CullingValues::new(),
                    &edit,
                    true,
                ));
            }
        }
        Ok(writes)
    }

    async fn publish(&self, photo: &Location, cancellation: &CancellationToken) {
        let Some((photo_key, sidecar, sidecar_key)) =
            current_keys(&self.providers, photo, cancellation).await
        else {
            return;
        };
        let target = if sidecar.is_some() {
            "sidecar"
        } else {
            "embedded"
        };
        self.hub
            .publish(&[FileChange::AnnotationsWritten(AnnotationsWritten {
                photo: photo.clone(),
                photo_key,
                sidecar,
                sidecar_key,
                fields: Vec::new(),
                target: target.to_owned(),
            })])
            .await;
    }
}

enum Refusal {
    Unsupported,
    /// A sidecar that is not usable XMP is left alone.
    Sidecar(String),
    /// The image cannot be rewritten safely.
    Image(String),
    Failed(ExecutionError),
}

impl From<ExecutionError> for Refusal {
    fn from(error: ExecutionError) -> Self {
        Self::Failed(error)
    }
}

fn sidecar_refusal(error: XmpWriteError) -> Refusal {
    Refusal::Sidecar(error.to_string())
}

fn write_of(
    location: &Location,
    bytes: Vec<u8>,
    before: &CullingValues,
    edit: &CullingEdit,
    created: bool,
) -> Write {
    let (written, previous) = difference(before, edit);
    Write {
        location: location.clone(),
        bytes,
        effect: Effect {
            location: location.clone(),
            written,
            previous,
            created,
        },
    }
}

#[async_trait]
impl OperationExecutor for CullingExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::with_capacity(self.sources.len());
        for location in &self.sources {
            if cancellation.is_cancelled() {
                return Err(VfsError::Cancelled.into());
            }
            let provider = self.providers.resolve(location)?;
            let summary = provider
                .inspect(&entry_of(location), cancellation.clone())
                .await?;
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
        let photo = &item.entry.location;
        let _guard = WRITES.lock().await;
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled.into());
        }
        let writes = match self.prepare(photo, cancellation).await {
            Ok(writes) => writes,
            Err(Refusal::Failed(error)) => return Err(error),
            Err(refusal) => {
                let (code, message, detail) = match refusal {
                    Refusal::Sidecar(detail) => (
                        codes::entry_error::PHOTO_SIDECAR_UNUSABLE,
                        "The existing sidecar is not valid XMP and was left alone.",
                        Some(detail),
                    ),
                    Refusal::Image(detail) => (
                        codes::entry_error::PHOTO_IMAGE_UNUSABLE,
                        "The photo's metadata cannot be rewritten safely.",
                        Some(detail),
                    ),
                    Refusal::Unsupported | Refusal::Failed(_) => (
                        codes::entry_error::IMAGE_FORMAT_UNSUPPORTED,
                        "Not a photo, so nothing was changed.",
                        None,
                    ),
                };
                let mut entry = OperationEntryError::new(item.entry.clone(), message)
                    .with_code(code)
                    .with_param("name", photo.name().unwrap_or_default());
                if let Some(detail) = detail {
                    entry = entry.with_param("detail", detail);
                }
                progress.report_bytes(item.bytes);
                return Ok(ExecutionOutcome::CompletedWithWarnings(vec![entry]));
            }
        };
        let changed = !writes.is_empty();
        for write in writes {
            let provider = self.providers.resolve(&write.location)?;
            if write.effect.created {
                // Never replaces a file that appeared in the meantime.
                write_new(&provider, &write.location, &write.bytes, cancellation).await?;
            } else {
                replace_content(
                    &provider,
                    &entry_of(&write.location),
                    &write.bytes,
                    &self.temporary,
                    cancellation,
                )
                .await?;
                touch(&provider, &write.location, cancellation).await;
            }
            self.effects
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(write.effect);
        }
        if changed {
            self.publish(photo, cancellation).await;
        }
        progress.report_bytes(item.bytes);
        Ok(ExecutionOutcome::Completed)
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
        _cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        // A sidecar shared by a RAW+JPEG pair may have been written twice: undo it once.
        let mut order: Vec<String> = Vec::new();
        let mut merged: HashMap<String, Effect> = HashMap::new();
        for effect in self
            .effects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            match merged.get_mut(&effect.location.uri) {
                Some(first) => {
                    for (name, value) in &effect.written {
                        match first.written.iter_mut().find(|(n, _)| n == name) {
                            Some(written) => written.1.clone_from(value),
                            None => first.written.push((name.clone(), value.clone())),
                        }
                    }
                    for previous in &effect.previous {
                        if !first.previous.iter().any(|(n, _)| *n == previous.0) {
                            first.previous.push(previous.clone());
                        }
                    }
                }
                None => {
                    order.push(effect.location.uri.clone());
                    merged.insert(effect.location.uri.clone(), effect.clone());
                }
            }
        }
        if order.is_empty() {
            return Ok(OperationUndo::unavailable(
                codes::undo::NOTHING_TO_UNDO,
                "No file was changed.",
            ));
        }
        let actions = order
            .iter()
            .filter_map(|uri| merged.remove(uri))
            .map(|effect| UndoAction::RestoreXmpProperties {
                entry: entry_of(&effect.location),
                written: effect.written,
                previous: effect.previous,
                created: effect.created,
            })
            .collect();
        Ok(OperationUndo::available(UndoPlan { actions }))
    }
}

fn changed_since() -> ExecutionError {
    ExecutionError::from(fm_operations::CodedFailure::new(
        codes::failure::UNDO_OUTPUT_CHANGED,
        "The values changed after they were written, so they cannot be restored safely.",
    ))
}

/// Puts the previous values back in a sidecar or JPEG, only while it still holds the written
/// ones. A sidecar this application created and nobody touched since is removed again. With
/// `apply_changes` off this only checks.
pub(crate) async fn restore_properties(
    providers: &ProviderRegistry,
    entry: &EntryRef,
    written: &[(String, Option<String>)],
    previous: &[(String, Option<String>)],
    created: bool,
    apply_changes: bool,
    cancellation: &CancellationToken,
) -> Result<(), ExecutionError> {
    let _guard = WRITES.lock().await;
    let provider: Arc<dyn FileSystemProvider> = providers.resolve(&entry.location)?;
    let entry = entry_of(&entry.location);
    let bytes = match read_all(&provider, &entry, cancellation).await {
        Ok(bytes) => bytes,
        Err(ExecutionError::Provider(VfsError::NotFound { .. })) => {
            return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                codes::failure::UNDO_OUTPUT_MISSING,
                "The edited file is missing, so it cannot be restored safely.",
            )));
        }
        Err(error) => return Err(error),
    };
    let is_sidecar = entry
        .location
        .name()
        .is_ok_and(|name| name.to_ascii_lowercase().ends_with(".xmp"));
    let current = if is_sidecar {
        read_culling_xmp(&bytes).map_err(failed)?
    } else {
        read_embedded_culling(&bytes).map_err(failed)?
    };
    let written = to_edit(written);
    if written
        .iter()
        .any(|(property, value)| current.get(property) != value.as_ref())
    {
        return Err(changed_since());
    }
    if !apply_changes {
        return Ok(());
    }
    if created && write_culling_xmp(None, &written).map_err(failed)?.as_ref() == Some(&bytes) {
        provider
            .remove(
                &entry,
                RemoveOptions {
                    recursive: false,
                    use_trash: false,
                },
                cancellation.clone(),
            )
            .await?;
        return Ok(());
    }
    let previous = to_edit(previous);
    let restored = if is_sidecar {
        write_culling_xmp(Some(&bytes), &previous).map_err(failed)?
    } else {
        write_culling_jpeg(&bytes, &previous).map_err(failed)?
    };
    if let Some(restored) = restored {
        let temporary = Mutex::new(None);
        replace_content(&provider, &entry, &restored, &temporary, cancellation).await?;
        touch(&provider, &entry.location, cancellation).await;
    }
    Ok(())
}
