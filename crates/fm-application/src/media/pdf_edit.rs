//! PDF tools as a cancellable operation (task 0537). Results are new files; the edits
//! themselves are `fm_metadata`'s. A file that cannot be edited is reported.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use fm_domain::{EntryKind, Location};
use fm_metadata::{
    Compression, PageSize, PdfError, PdfSource, arrange_pages, compress_pdf, delete_pages,
    every_n_pages, extract_pages, images_to_pdf, load_pdf, merge_pdfs, parse_page_ranges,
    rotate_pages,
};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationEntryError,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan,
};
use fm_transport_dto::{
    PdfActionDto, PdfCompressionDto, PdfEditDto, PdfPageSizeDto, StartOperationRequestDto,
};
use fm_vfs::{EntryRef, ProviderCapabilities, ProviderRegistry, VfsError};
use tokio_util::sync::CancellationToken;

use crate::automation::plan::valid_name;
use crate::error::ApplicationError;
use crate::media::image_metadata_edit::{entry_of, read_all};
use crate::media::new_output::{NewOutput, Written};
use crate::operations::operation_planner::fingerprint;
use crate::rejection::{Rejection, reason};

const MAX_SOURCES: usize = 2_000;
/// Largest input, or set of joined inputs, held in memory.
const MAX_INPUT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_PARTS: usize = 2_000;

fn compression(level: PdfCompressionDto) -> Compression {
    // About 110, 150 and 220 dots per inch on A4.
    let (max_dimension, quality) = match level {
        PdfCompressionDto::Screen => (1_280, 55),
        PdfCompressionDto::Email => (1_754, 70),
        PdfCompressionDto::Print => (2_560, 82),
    };
    Compression {
        max_dimension,
        quality,
    }
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::InvalidRequest(message.to_owned())
}

/// Whether the action joins all sources into one result.
fn joins(action: PdfActionDto) -> bool {
    matches!(action, PdfActionDto::Merge | PdfActionDto::ImagesToPdf)
}

const DEFAULT_PART_NAME: &str = "{name}-part{n}";

/// The split name template of an edit; the default when none is given.
fn part_template(edit: &PdfEditDto) -> &str {
    edit.name_template
        .as_deref()
        .map(str::trim)
        .filter(|template| !template.is_empty())
        .unwrap_or(DEFAULT_PART_NAME)
}

/// The file name of part `number` of the source called `stem`.
fn part_name(template: &str, stem: &str, number: &str) -> String {
    // The template is checked to hold no other braces, so a stem cannot become a placeholder.
    let parts: Vec<String> = template
        .split("{name}")
        .map(|part| part.replace("{n}", number))
        .collect();
    let name = parts.join(stem);
    if name.to_ascii_lowercase().ends_with(".pdf") {
        name
    } else {
        format!("{name}.pdf")
    }
}

/// A template must give every part its own plain file name, also across `sources` files.
pub(crate) fn check_names(edit: &PdfEditDto, sources: usize) -> Result<(), ApplicationError> {
    if edit.action == PdfActionDto::Split {
        let template = part_template(edit);
        let filled = template.replace("{name}", "x").replace("{n}", "1");
        if !template.contains("{n}") || filled.contains(['{', '}']) || !valid_name(&filled) {
            return Err(invalid(
                "the name of the parts needs {n}, may use {name}, and cannot be a path",
            ));
        }
        if sources > 1 && !template.contains("{name}") {
            return Err(invalid(
                "with several files the name of the parts needs {name}",
            ));
        }
    }
    if let Some(name) = edit.name.as_deref().map(str::trim)
        && !name.is_empty()
        && !valid_name(name)
    {
        return Err(invalid("not a file name"));
    }
    Ok(())
}

/// Builds the executor for a validated `editPdf` request.
pub(crate) fn plan_edit_pdf(
    providers: &ProviderRegistry,
    request: &StartOperationRequestDto,
) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
    let edit = request
        .pdf_edit
        .clone()
        .ok_or_else(|| invalid("editPdf requires pdfEdit"))?;
    if request.sources.is_empty() || request.sources.len() > MAX_SOURCES {
        return Err(ApplicationError::from(
            Rejection::new(
                reason::SELECTION_SIZE,
                format!("editPdf needs between 1 and {MAX_SOURCES} files"),
            )
            .with("max", MAX_SOURCES),
        ));
    }
    if edit.action == PdfActionDto::Rotate && !matches!(edit.degrees, Some(90 | 180 | 270)) {
        return Err(invalid("rotate needs 90, 180 or 270 degrees"));
    }
    if matches!(edit.action, PdfActionDto::Extract | PdfActionDto::Delete) && edit.pages.is_empty()
    {
        return Err(invalid("choose the pages"));
    }
    if edit.action == PdfActionDto::Split
        && edit.every.is_none_or(|size| size == 0)
        && edit.pages.is_empty()
    {
        return Err(invalid("split needs page ranges or a part size"));
    }
    if edit.action == PdfActionDto::Arrange
        && (edit.arrangement.is_empty() || request.sources.len() != 1)
    {
        return Err(invalid("arrange needs the pages of one file"));
    }
    check_names(&edit, request.sources.len())?;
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
    Ok(Arc::new(EditPdfExecutor {
        providers: providers.clone(),
        sources,
        edit,
        created: Mutex::new(Vec::new()),
        replaced: Mutex::new(false),
        done: Mutex::new(HashSet::new()),
        temporary: Mutex::new(None),
        conflicting: Mutex::new(None),
    }))
}

struct EditPdfExecutor {
    providers: ProviderRegistry,
    /// Source file and the folder its result goes to.
    sources: Vec<(Location, Location)>,
    edit: PdfEditDto,
    /// Results written as new files, for undo.
    created: Mutex<Vec<Location>>,
    replaced: Mutex<bool>,
    /// Outputs already dealt with, so that resolving a conflict does not write a part twice.
    done: Mutex<HashSet<(Location, String)>>,
    temporary: Mutex<Option<Location>>,
    /// The output a conflict is being asked about; a one-off answer is for it alone.
    conflicting: Mutex<Option<(Location, String)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn untouched(entry: &EntryRef, name: &str, reason: &str, message: &str) -> ExecutionOutcome {
    ExecutionOutcome::CompletedWithWarnings(vec![
        OperationEntryError::new(entry.clone(), format!("{name}: {message}."))
            .with_code(fm_operations::codes::entry_error::PDF_NOT_EDITED)
            .with_param("name", name)
            .with_param("reason", reason),
    ])
}

fn reason_of(error: &PdfError) -> &'static str {
    match error {
        PdfError::Unreadable(_) => "unreadable",
        PdfError::PasswordRequired => "passwordRequired",
        PdfError::InvalidPages(_) => "invalidPages",
        PdfError::Picture(_) => "picture",
        PdfError::NoGain => "noGain",
        PdfError::Write(_) => "unwritable",
    }
}

fn stem(location: &Location) -> String {
    let name = location.name().unwrap_or_default();
    name.rsplit_once('.')
        .map_or(name.clone(), |(stem, _)| stem.to_owned())
}

/// Why nothing was written for an item: the file and the error.
type Failure = (String, PdfError);

/// Output names and contents for one source.
fn transform(
    edit: &PdfEditDto,
    location: &Location,
    bytes: &[u8],
) -> Result<Vec<(String, Vec<u8>)>, PdfError> {
    let source = load_pdf(bytes, edit.password.as_deref())?;
    let keep = !edit.remove_protection;
    let stem = stem(location);
    let selected = |source: &PdfSource| -> Result<Vec<u32>, PdfError> {
        if edit.pages.trim().is_empty() {
            return Ok(Vec::new());
        }
        Ok(parse_page_ranges(&edit.pages, source.page_count())?.concat())
    };
    Ok(match edit.action {
        PdfActionDto::Split => {
            let groups = match edit.every.filter(|size| *size > 0) {
                Some(size) => every_n_pages(source.page_count(), size),
                None => parse_page_ranges(&edit.pages, source.page_count())?,
            };
            if groups.len() > MAX_PARTS {
                return Err(PdfError::InvalidPages("too many parts".into()));
            }
            let width = groups.len().to_string().len();
            groups
                .iter()
                .enumerate()
                .map(|(index, pages)| {
                    Ok((
                        part_name(
                            part_template(edit),
                            &stem,
                            &format!("{:0width$}", index + 1),
                        ),
                        extract_pages(&source, pages, keep)?,
                    ))
                })
                .collect::<Result<_, PdfError>>()?
        }
        PdfActionDto::Extract => vec![(
            format!("{stem}-pages.pdf"),
            extract_pages(&source, &selected(&source)?, keep)?,
        )],
        PdfActionDto::Delete => vec![(
            format!("{stem}-edited.pdf"),
            delete_pages(&source, &selected(&source)?, keep)?,
        )],
        PdfActionDto::Rotate => vec![(
            format!("{stem}-rotated.pdf"),
            rotate_pages(
                &source,
                &selected(&source)?,
                i64::from(edit.degrees.unwrap_or(90)),
                keep,
            )?,
        )],
        PdfActionDto::Compress => vec![(
            format!("{stem}-compressed.pdf"),
            compress_pdf(&source, compression(edit.compression), keep)?,
        )],
        PdfActionDto::Arrange => {
            let pages: Vec<(u32, u16)> = edit
                .arrangement
                .iter()
                .map(|page| (page.page, page.rotate))
                .collect();
            let name = edit
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map_or_else(|| format!("{stem}-edited.pdf"), str::to_owned);
            vec![(name, arrange_pages(&source, &pages, keep)?)]
        }
        PdfActionDto::Merge | PdfActionDto::ImagesToPdf => Vec::new(),
    })
}

/// The one result of joining all sources.
fn join(
    edit: &PdfEditDto,
    inputs: &[(Location, Vec<u8>)],
) -> Result<Vec<(String, Vec<u8>)>, Failure> {
    let first = inputs.first().map(|(location, _)| stem(location));
    let name_of = |location: &Location| location.name().unwrap_or_default();
    let fallback = if edit.action == PdfActionDto::Merge {
        "merged".to_owned()
    } else {
        first.unwrap_or_default()
    };
    let name = edit
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("{fallback}.pdf"), str::to_owned);
    let bytes = if edit.action == PdfActionDto::Merge {
        let mut sources = Vec::with_capacity(inputs.len());
        for (location, bytes) in inputs {
            let source = load_pdf(bytes, edit.password.as_deref())
                .map_err(|error| (name_of(location), error))?;
            sources.push((stem(location), source));
        }
        merge_pdfs(sources, !edit.remove_protection).map_err(|error| (name.clone(), error))?
    } else {
        // One at a time, so that a bad picture can be named.
        for (location, bytes) in inputs {
            fm_metadata::check_picture(bytes).map_err(|error| (name_of(location), error))?;
        }
        let size = match edit.page_size {
            PdfPageSizeDto::Fit => PageSize::Fit,
            PdfPageSizeDto::A4 => PageSize::A4,
            PdfPageSizeDto::Letter => PageSize::Letter,
        };
        images_to_pdf(inputs.iter().map(|(_, bytes)| bytes.as_slice()), size)
            .map_err(|error| (name.clone(), error))?
    };
    Ok(vec![(name, bytes)])
}

#[async_trait]
impl OperationExecutor for EditPdfExecutor {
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
        if joins(self.edit.action) {
            let total = items.iter().map(|item| item.bytes).sum();
            items.truncate(1);
            for item in &mut items {
                item.bytes = total;
            }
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
            .ok_or_else(|| ExecutionError::Failed("PDF plan entry is missing".into()))?;
        let folder = self.sources[index].1.clone();
        let source_provider = self.providers.resolve(&item.entry.location)?;
        let own_name = item.entry.location.name().unwrap_or_default();
        if item.bytes > MAX_INPUT_BYTES {
            progress.report_bytes(item.bytes);
            return Ok(untouched(
                &item.entry,
                &own_name,
                "tooLarge",
                "too large to edit",
            ));
        }
        let wanted = if joins(self.edit.action) {
            &self.sources[..]
        } else {
            &self.sources[index..=index]
        };
        let mut inputs = Vec::with_capacity(wanted.len());
        for (location, _) in wanted {
            let provider = self.providers.resolve(location)?;
            let bytes = read_all(&provider, &entry_of(location), cancellation).await?;
            inputs.push((location.clone(), bytes));
        }
        let edit = self.edit.clone();
        // Parsing and re-encoding are CPU work that must not stall the runtime.
        let outputs = tokio::task::spawn_blocking(move || -> Result<_, Failure> {
            if joins(edit.action) {
                return join(&edit, &inputs);
            }
            let Some((location, bytes)) = inputs.first() else {
                return Ok(Vec::new());
            };
            transform(&edit, location, bytes)
                .map_err(|error| (location.name().unwrap_or_default(), error))
        })
        .await
        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let outputs = match outputs {
            Ok(outputs) => outputs,
            Err((name, error)) => {
                progress.report_bytes(item.bytes);
                return Ok(untouched(
                    &item.entry,
                    &name,
                    reason_of(&error),
                    &error.to_string(),
                ));
            }
        };
        let folder_provider = self.providers.resolve(&folder)?;
        let mut skipped = 0;
        let total = outputs.len();
        for (name, bytes) in outputs {
            if cancellation.is_cancelled() {
                return Err(ExecutionError::Provider(VfsError::Cancelled));
            }
            let key = (item.entry.location.clone(), name.clone());
            if lock(&self.done).contains(&key) {
                continue;
            }
            // An answer for one name must not overwrite another, unless it was for all.
            let answered =
                progress.applies_to_all() || lock(&self.conflicting).as_ref() == Some(&key);
            let written = NewOutput {
                source_provider: &source_provider,
                source: &item.entry,
                folder_provider: &folder_provider,
                folder: &folder,
                name: &name,
                policy: operation.conflict_policy,
                resolution: resolution.filter(|_| answered),
                temporary: &self.temporary,
            }
            .write(&bytes, cancellation)
            .await;
            let written = match written {
                Ok(written) => written,
                Err(error) => {
                    if matches!(error, ExecutionError::Conflict(_)) {
                        *lock(&self.conflicting) = Some(key);
                    }
                    return Err(error);
                }
            };
            match written {
                Written::Skipped => skipped += 1,
                Written::Created { location, .. } => lock(&self.created).push(location),
                Written::Replaced { .. } => *lock(&self.replaced) = true,
            }
            lock(&self.done).insert(key);
        }
        progress.report_bytes(item.bytes);
        Ok(if total > 0 && skipped == total {
            ExecutionOutcome::Skipped
        } else {
            ExecutionOutcome::Completed
        })
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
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
