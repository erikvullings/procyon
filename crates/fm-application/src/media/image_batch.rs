//! Batch image transforms as a cancellable operation (task 0536): each picture becomes a new
//! file beside it (or in a chosen folder). The pixels work is `fm_metadata::transform_image`.
//!
//! A picture that cannot be transformed is reported and the batch carries on.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use fm_domain::{EntryKind, Location};
use fm_metadata::{
    ColorHandling, ImageBatchError, ImageNote, ImagePlan, KeptField, MetadataPolicy, OutputFormat,
    Resize, ResizeTo, TransformedImage, Turn, UnalignedRotation, image_dimensions,
};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationEntryError,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan,
};
use fm_transport_dto::{
    ImageColorDto, ImageFormatDto, ImageKeptFieldDto, ImageMetadataPolicyDto, ImageResizeModeDto,
    ImageTransformDto, ImageTurnDto, ImageUnalignedDto, StartOperationRequestDto,
};
use fm_vfs::{EntryRef, ProviderCapabilities, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::image_codecs;
use crate::media::image_metadata_edit::{entry_of, read_all};
use crate::media::new_output::{NewOutput, Written};
use crate::media::transform_ahead::{Loaded, TransformAhead, cpu_budget};
use crate::operations::operation_planner::fingerprint;
use crate::rejection::{Rejection, reason};

const MAX_SOURCES: usize = 5_000;
/// Largest image read into memory.
const MAX_IMAGE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_SUFFIX_CHARS: usize = 40;

fn image_plan(dto: &ImageTransformDto) -> ImagePlan {
    ImagePlan {
        turn: dto.turn.map(|turn| match turn {
            ImageTurnDto::Clockwise => Turn::Clockwise,
            ImageTurnDto::Half => Turn::Half,
            ImageTurnDto::Anticlockwise => Turn::Anticlockwise,
            ImageTurnDto::FlipHorizontal => Turn::FlipHorizontal,
            ImageTurnDto::FlipVertical => Turn::FlipVertical,
        }),
        rotate_pixels: dto.rotate_pixels,
        unaligned: match dto.unaligned.unwrap_or_default() {
            ImageUnalignedDto::Reencode => UnalignedRotation::Reencode,
            ImageUnalignedDto::OrientationTag => UnalignedRotation::OrientationTag,
        },
        color: dto.color.map(|color| match color {
            ImageColorDto::Srgb => ColorHandling::Srgb,
            ImageColorDto::Keep => ColorHandling::Keep,
        }),
        resize: dto.resize.map(|resize| Resize {
            to: match resize.mode {
                ImageResizeModeDto::LongestSide => ResizeTo::LongestSide(resize.value),
                ImageResizeModeDto::Width => ResizeTo::Width(resize.value),
                ImageResizeModeDto::Height => ResizeTo::Height(resize.value),
                ImageResizeModeDto::Percent => ResizeTo::Percent(resize.value),
            },
            only_shrink: resize.only_shrink,
        }),
        format: dto.format.map(|format| match format {
            ImageFormatDto::Jpeg => OutputFormat::Jpeg,
            ImageFormatDto::Png => OutputFormat::Png,
            ImageFormatDto::Webp => OutputFormat::Webp,
            ImageFormatDto::Tiff => OutputFormat::Tiff,
            ImageFormatDto::Avif => OutputFormat::Avif,
            ImageFormatDto::Heic => OutputFormat::Heic,
        }),
        quality: dto.quality,
        metadata: match dto.metadata {
            ImageMetadataPolicyDto::Keep => MetadataPolicy::Keep,
            ImageMetadataPolicyDto::RemoveLocation => MetadataPolicy::RemoveLocation,
            ImageMetadataPolicyDto::Strip => MetadataPolicy::Strip(
                dto.keep
                    .iter()
                    .map(|field| match field {
                        ImageKeptFieldDto::Copyright => KeptField::Copyright,
                        ImageKeptFieldDto::Author => KeptField::Author,
                        ImageKeptFieldDto::DateTaken => KeptField::DateTaken,
                    })
                    .collect(),
            ),
        },
    }
}

/// `suffix` must stay part of a file name.
fn valid_suffix(suffix: &str) -> bool {
    suffix.chars().count() <= MAX_SUFFIX_CHARS
        && !suffix
            .chars()
            .any(|character| character.is_control() || "/\\:*?\"<>|".contains(character))
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::InvalidRequest(message.to_owned())
}

/// Memory, in MiB, the pictures of one operation may take while being worked on.
const MEMORY_BUDGET_MIB: u32 = 1_536;
/// Bytes of working memory per pixel: decoded, resized and encoded copies.
const BYTES_PER_PIXEL: u64 = 16;
/// What is assumed for a picture whose size the header does not give away (HEIC).
const ASSUMED_PIXELS: u64 = 48_000_000;

type Transformation = Result<TransformedImage, ImageBatchError>;
type Ahead = TransformAhead<Vec<u8>, Transformation>;

fn ahead(plan: ImagePlan) -> Ahead {
    // One more than can compute, so a finished one never leaves a core waiting.
    TransformAhead::new(
        cpu_budget() + 1,
        MEMORY_BUDGET_MIB,
        move |bytes: Vec<u8>, cancellation: &CancellationToken| {
            image_codecs::transform(&bytes, &plan, cancellation)
        },
    )
}

/// The memory working on `bytes` is likely to take.
fn mebibytes(bytes: &[u8]) -> u64 {
    let pixels = image_dimensions(bytes).map_or(ASSUMED_PIXELS, |(width, height)| {
        u64::from(width).saturating_mul(u64::from(height))
    });
    let total = pixels
        .saturating_mul(BYTES_PER_PIXEL)
        .saturating_add(bytes.len() as u64);
    total >> 20
}

/// Builds the executor for a validated `transformImages` request.
pub(crate) fn plan_transform_images(
    providers: &ProviderRegistry,
    request: &StartOperationRequestDto,
) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
    let transform = request
        .image_transform
        .as_ref()
        .ok_or_else(|| invalid("transformImages requires imageTransform"))?;
    if request.sources.is_empty() || request.sources.len() > MAX_SOURCES {
        return Err(ApplicationError::from(
            Rejection::new(
                reason::SELECTION_SIZE,
                format!("transformImages needs between 1 and {MAX_SOURCES} files"),
            )
            .with("max", MAX_SOURCES),
        ));
    }
    if !(1..=100).contains(&transform.quality) {
        return Err(invalid("quality must be between 1 and 100"));
    }
    if !valid_suffix(&transform.suffix) {
        return Err(invalid("the suffix cannot be part of a file name"));
    }
    let destination: Option<Location> = request.destination.clone().map(Into::into);
    let mut sources = Vec::with_capacity(request.sources.len());
    for source in &request.sources {
        let location: Location = source.clone().into();
        providers.resolve(&location)?;
        let folder = match &destination {
            Some(folder) => folder.clone(),
            None => location.parent().ok().flatten().ok_or_else(|| {
                ApplicationError::from(Rejection::new(
                    reason::FILE_NEEDS_FOLDER,
                    "a file needs a folder",
                ))
            })?,
        };
        providers
            .resolve(&folder)?
            .capabilities_for(&folder)?
            .require(ProviderCapabilities::WRITE)?;
        sources.push((location, folder));
    }
    Ok(Arc::new(TransformImagesExecutor {
        providers: providers.clone(),
        sources,
        ahead: ahead(image_plan(transform)),
        suffix: transform.suffix.clone(),
        created: Mutex::new(Vec::new()),
        replaced: Mutex::new(false),
        temporary: Mutex::new(None),
    }))
}

struct TransformImagesExecutor {
    providers: ProviderRegistry,
    /// Source file and the folder its result goes to.
    sources: Vec<(Location, Location)>,
    ahead: Ahead,
    suffix: String,
    /// Results written as new files, for undo.
    created: Mutex<Vec<Location>>,
    replaced: Mutex<bool>,
    temporary: Mutex<Option<Location>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A picture that was left alone, with why.
fn untouched(entry: &EntryRef, reason: &str, message: &str) -> ExecutionOutcome {
    let name = entry.location.name().unwrap_or_default();
    ExecutionOutcome::CompletedWithWarnings(vec![
        OperationEntryError::new(entry.clone(), format!("{name}: {message}."))
            .with_code(fm_operations::codes::entry_error::IMAGE_NOT_TRANSFORMED)
            .with_param("name", &name)
            .with_param("reason", reason),
    ])
}

fn reason_of(error: &ImageBatchError) -> &'static str {
    match error {
        ImageBatchError::UnsupportedFormat => "unsupportedFormat",
        ImageBatchError::NothingToDo => "nothingToDo",
        ImageBatchError::InvalidValue => "invalidValue",
        ImageBatchError::Decode(_) => "unreadable",
        ImageBatchError::Encode(_) => "unwritable",
    }
}

impl TransformImagesExecutor {
    /// The bytes of the picture at `index`, or `None` for one too large to take on.
    async fn load(
        &self,
        index: usize,
        cancellation: &CancellationToken,
    ) -> Result<Option<Loaded<Vec<u8>>>, ExecutionError> {
        let (location, _) = self
            .sources
            .get(index)
            .ok_or_else(|| ExecutionError::Failed("image plan entry is missing".into()))?;
        let provider = self.providers.resolve(location)?;
        let summary = provider
            .inspect(&entry_of(location), cancellation.clone())
            .await?;
        if summary.size.unwrap_or(0) > MAX_IMAGE_BYTES {
            return Ok(None);
        }
        let entry = EntryRef {
            id: summary.id,
            location: summary.location,
        };
        let bytes = read_all(&provider, &entry, cancellation).await?;
        Ok(Some(Loaded {
            mebibytes: mebibytes(&bytes),
            input: bytes,
        }))
    }
}

#[async_trait]
impl OperationExecutor for TransformImagesExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::with_capacity(self.sources.len());
        for (location, _) in &self.sources {
            let provider = self.providers.resolve(location)?;
            let summary = provider
                .inspect(&entry_of(location), cancellation.clone())
                .await?;
            if summary.kind != EntryKind::File {
                return Err(ExecutionError::from(
                    fm_operations::CodedFailure::new(
                        fm_operations::codes::failure::NOT_REGULAR_FILE,
                        format!("{} is not a regular file", summary.name),
                    )
                    .with_param("name", &summary.name),
                ));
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
        operation: &Operation,
        item: &PlanItem,
        resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let index = self
            .sources
            .iter()
            .position(|(location, _)| *location == item.entry.location)
            .ok_or_else(|| ExecutionError::Failed("image plan entry is missing".into()))?;
        let folder = self.sources[index].1.clone();
        let source_provider = self.providers.resolve(&item.entry.location)?;
        if item.bytes > MAX_IMAGE_BYTES {
            progress.report_bytes(item.bytes);
            return Ok(untouched(&item.entry, "tooLarge", "too large to transform"));
        }
        let load = |at: usize| self.load(at, cancellation);
        let Some(computed) = self
            .ahead
            .result(index, self.sources.len(), load, cancellation)
            .await?
        else {
            return Err(ExecutionError::Failed("image was not transformed".into()));
        };
        // Before the result is looked at: stopped work is not a picture that failed.
        if cancellation.is_cancelled() {
            return Err(ExecutionError::Provider(fm_vfs::VfsError::Cancelled));
        }
        let image = match &computed.value {
            Ok(image) => image,
            Err(error) => {
                progress.report_bytes(item.bytes);
                return Ok(untouched(&item.entry, reason_of(error), &error.to_string()));
            }
        };
        let source_name = item.entry.location.name().unwrap_or_default();
        let stem = source_name
            .rsplit_once('.')
            .map_or(source_name.as_str(), |(stem, _)| stem);
        let name = format!("{stem}{}.{}", self.suffix, image.extension);
        let folder_provider = self.providers.resolve(&folder)?;
        let written = NewOutput {
            source_provider: &source_provider,
            source: &item.entry,
            folder_provider: &folder_provider,
            folder: &folder,
            name: &name,
            policy: operation.conflict_policy,
            resolution,
            temporary: &self.temporary,
        }
        .write(&image.bytes, cancellation)
        .await?;
        let name = match written {
            Written::Skipped => return Ok(ExecutionOutcome::Skipped),
            Written::Created { location, name } => {
                lock(&self.created).push(location);
                name
            }
            Written::Replaced { name } => {
                *lock(&self.replaced) = true;
                name
            }
        };
        progress.report_bytes(item.bytes);
        // Re-encoding is what was asked for; losses are not.
        let losses: Vec<&str> = image
            .notes
            .iter()
            .filter(|note| **note != ImageNote::Reencoded)
            .map(|note| note.id())
            .collect();
        if losses.is_empty() {
            return Ok(ExecutionOutcome::Completed);
        }
        let notes = losses.join(",");
        Ok(ExecutionOutcome::CompletedWithWarnings(vec![
            OperationEntryError::new(item.entry.clone(), format!("Written as {name}: {notes}."))
                .with_code(fm_operations::codes::entry_error::IMAGE_WRITTEN_WITH_LOSS)
                .with_param("name", &name)
                .with_param("notes", notes),
        ]))
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        self.ahead.clear().await;
        let temporary = lock(&self.temporary).take();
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
        if *lock(&self.replaced) {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::REPLACED_EXISTING,
                "An existing file was replaced, which cannot be brought back.",
            ));
        }
        let created = lock(&self.created).clone();
        if created.is_empty() {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::NOTHING_TO_UNDO,
                "No file was changed.",
            ));
        }
        let mut entries = Vec::with_capacity(created.len());
        for location in created {
            let provider = self.providers.resolve(&location)?;
            entries.push(fingerprint(&provider, &location, cancellation).await?);
        }
        Ok(OperationUndo::available(UndoPlan {
            actions: vec![UndoAction::RemoveCreated { entries }],
        }))
    }
}
