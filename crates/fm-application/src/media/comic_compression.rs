//! Comic compression as a cancellable operation (task 0562).
//!
//! The `compress_comics` library does the work on native paths, so only local CBR and CBZ files
//! (and folders holding them) are accepted. Each comic runs on a blocking thread and honours the
//! operation's cancellation. Copies are new `.cbr` files next to their input; an overwrite
//! replaces the input and keeps it as `<stem>_original.<ext>`. Both are undoable: a copy is
//! removed, an overwrite puts the original back.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use compress_comics::{
    ComicType, CopyNaming, Error as ComicError, ImageResizeMode, Landscape, Options, Outcome,
    OutputFormat, OutputMode,
};
use fm_domain::{EntryKind, Location};
use fm_operations::{
    ConflictResolution, EntryFingerprint, ExecutionError, ExecutionOutcome, Operation,
    OperationEntryError, OperationExecutor, OperationPlan, OperationProgressReporter,
    OperationUndo, PauseToken, PlanItem, UndoAction, UndoPlan,
};
use fm_transport_dto::{
    ComicCompressionDto, ComicCopyNamingDto, ComicFormatDto, ComicLandscapeDto, ComicOutputDto,
    ComicResizeModeDto, StartOperationRequestDto,
};
use fm_vfs::{EntryRef, FileSystemProvider, ProviderCapabilities, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::image_metadata_edit::{entry_of, sibling};
use crate::operations::operation_planner::fingerprint;

/// Most sources one operation accepts; folders expand into their comics after this check.
const MAX_SOURCES: usize = 2_000;
/// Most comics one operation compresses.
const MAX_COMICS: usize = 20_000;

/// Converts the wire options into the library's options, rejecting values the library would
/// refuse for every file.
pub(crate) fn options_from_dto(dto: &ComicCompressionDto) -> Result<Options, ApplicationError> {
    if !(1..=100).contains(&dto.quality) {
        return Err(ApplicationError::InvalidRequest(
            "quality must be between 1 and 100".into(),
        ));
    }
    if dto.target_height == 0 || dto.max_dimension == 0 {
        return Err(ApplicationError::InvalidRequest(
            "target height and maximum dimension must be at least 1".into(),
        ));
    }
    if !dto.min_savings.is_finite() || !(0.0..=100.0).contains(&dto.min_savings) {
        return Err(ApplicationError::InvalidRequest(
            "minimum savings must be between 0 and 100 percent".into(),
        ));
    }
    let naming = match dto.copy_naming {
        ComicCopyNamingDto::Optimized => CopyNaming::Optimized,
        ComicCopyNamingDto::Compressed => CopyNaming::Compressed,
    };
    Ok(Options {
        quality: dto.quality,
        target_height: dto.target_height,
        max_dimension: dto.max_dimension,
        resize_mode: match dto.resize_mode {
            ComicResizeModeDto::Height => ImageResizeMode::Height,
            ComicResizeModeDto::Width => ImageResizeMode::Width,
            ComicResizeModeDto::Largest => ImageResizeMode::Largest,
            ComicResizeModeDto::Smallest => ImageResizeMode::Smallest,
        },
        format: match dto.format {
            ComicFormatDto::Webp => OutputFormat::Webp,
            ComicFormatDto::Png => OutputFormat::Png,
            ComicFormatDto::Jpeg => OutputFormat::Jpeg,
        },
        landscape: match dto.landscape {
            ComicLandscapeDto::Keep => Landscape::Keep,
            ComicLandscapeDto::Split => Landscape::Split,
            ComicLandscapeDto::Rotate => Landscape::Rotate,
        },
        skip_compression: dto.skip_compression,
        min_savings: dto.min_savings,
        dry_run: false,
        output: match dto.output {
            ComicOutputDto::Copy => OutputMode::Copy { dir: None, naming },
            // Procyon always keeps the original, so an overwrite can be undone.
            ComicOutputDto::Overwrite => OutputMode::Overwrite { backup: true },
        },
    })
}

/// Builds the executor for a validated `compressComics` request.
pub(crate) fn plan_compress_comics(
    providers: &ProviderRegistry,
    request: &StartOperationRequestDto,
) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
    let dto = request.comic_compression.as_ref().ok_or_else(|| {
        ApplicationError::InvalidRequest("compressComics requires comicCompression".into())
    })?;
    if request.sources.is_empty() || request.sources.len() > MAX_SOURCES {
        return Err(ApplicationError::InvalidRequest(format!(
            "compressComics needs between 1 and {MAX_SOURCES} sources"
        )));
    }
    let options = options_from_dto(dto)?;
    let mut sources = Vec::with_capacity(request.sources.len());
    for source in &request.sources {
        let location: Location = source.clone().into();
        let native = location.to_native_path().map_err(|_| {
            ApplicationError::InvalidRequest("compressComics works on local files only".into())
        })?;
        if !native.is_dir() && !is_comic(&native) {
            return Err(ApplicationError::InvalidRequest(format!(
                "{} is not a CBR or CBZ file",
                native.display()
            )));
        }
        providers
            .resolve(&location)?
            .capabilities_for(&location)?
            .require(ProviderCapabilities::WRITE)?;
        sources.push(location);
    }
    Ok(Arc::new(CompressComicsExecutor {
        providers: providers.clone(),
        sources,
        options,
        compressed: Mutex::new(Vec::new()),
    }))
}

fn is_comic(path: &Path) -> bool {
    matches!(
        compress_comics::detect_comic_file(path),
        Ok(comic) if matches!(comic.file_type, ComicType::Cbz | ComicType::Cbr)
    )
}

/// What one compressed comic changed, recorded for undo.
struct CompressedComic {
    original: Location,
    /// The original's fingerprint before the run.
    original_fingerprint: EntryFingerprint,
    /// A new file the run created (a copy, or the `.cbr` replacing a `.cbz`).
    created: Option<Location>,
    /// The original kept by an overwrite.
    backup: Option<Location>,
    /// Whether the overwrite result took the original's own name.
    in_place: bool,
}

struct CompressComicsExecutor {
    providers: ProviderRegistry,
    sources: Vec<Location>,
    options: Options,
    compressed: Mutex<Vec<CompressedComic>>,
}

/// The name a copy of `stem` gets, as `compress_comics` writes it.
fn copy_name(options: &Options, stem: &str) -> Option<String> {
    match options.output {
        OutputMode::Copy { naming, .. } => Some(match naming {
            CopyNaming::Optimized => format!(
                "{stem} optimized_{}_q{}.cbr",
                options.format.extension(),
                options.quality
            ),
            CopyNaming::Compressed => format!("{stem} compressed_q{}.cbr", options.quality),
        }),
        OutputMode::Overwrite { .. } => None,
    }
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("cbz")
        .to_owned()
}

/// Whether a file already sits at `location`.
async fn exists(
    provider: &Arc<dyn FileSystemProvider>,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<bool, ExecutionError> {
    match provider
        .inspect(&entry_of(location), cancellation.clone())
        .await
    {
        Ok(_) => Ok(true),
        Err(fm_vfs::VfsError::NotFound { .. }) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn entry_error(entry: &EntryRef, message: String, code: &str, name: &str) -> OperationEntryError {
    OperationEntryError::new(entry.clone(), message)
        .with_code(code)
        .with_param("name", name)
}

#[async_trait]
impl OperationExecutor for CompressComicsExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for source in &self.sources {
            let native = source
                .to_native_path()
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            if native.is_dir() {
                paths.extend(
                    compress_comics::find_comic_files(&native)
                        .into_iter()
                        .filter(|comic| matches!(comic.file_type, ComicType::Cbz | ComicType::Cbr))
                        .map(|comic| comic.path),
                );
            } else {
                paths.push(native);
            }
        }
        let mut seen = HashSet::new();
        paths.retain(|path| seen.insert(path.clone()));
        if paths.is_empty() {
            return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                fm_operations::codes::failure::NO_COMICS_FOUND,
                "No CBR or CBZ files were found in the selection.",
            )));
        }
        if paths.len() > MAX_COMICS {
            return Err(ExecutionError::Failed(format!(
                "compressComics handles at most {MAX_COMICS} comics per operation"
            )));
        }
        let mut items = Vec::with_capacity(paths.len());
        for path in paths {
            let location = Location::from_native_path(&path)
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            let provider = self.providers.resolve(&location)?;
            let entry = entry_of(&location);
            let summary = provider.inspect(&entry, cancellation.clone()).await?;
            if summary.kind != EntryKind::File {
                return Err(ExecutionError::from(
                    fm_operations::CodedFailure::new(
                        fm_operations::codes::failure::NOT_REGULAR_FILE,
                        format!("{} is not a regular file", summary.name),
                    )
                    .with_param("name", &summary.name),
                ));
            }
            provider
                .capabilities_for(&location)?
                .require(ProviderCapabilities::WRITE)?;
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

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        // The library removes its own temporary files, including on cancellation.
        Ok(())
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
        if cancellation.is_cancelled() {
            return Ok(ExecutionOutcome::Skipped);
        }
        let location = item.entry.location.clone();
        let provider = self.providers.resolve(&location)?;
        let native = location
            .to_native_path()
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let name = native
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let stem = file_stem(&native);
        let extension = extension_of(&native);

        // A copy must not replace an earlier copy; the library would overwrite it silently.
        if let Some(copy) = copy_name(&self.options, &stem) {
            let target = sibling(&location, &copy)?;
            if exists(&provider, &target, cancellation).await? {
                return Ok(ExecutionOutcome::CompletedWithWarnings(vec![entry_error(
                    &item.entry,
                    format!("Not compressed: {copy} already exists."),
                    fm_operations::codes::entry_error::COMIC_OUTPUT_EXISTS,
                    &copy,
                )]));
            }
        }

        let original_fingerprint = fingerprint(&provider, &location, cancellation).await?;
        let flag = Arc::new(AtomicBool::new(false));
        let watched = Arc::clone(&flag);
        let token = cancellation.clone();
        let watcher = tokio::spawn(async move {
            token.cancelled().await;
            watched.store(true, Ordering::Relaxed);
        });
        let options = self.options.clone();
        let run_path = native.clone();
        let run_flag = Arc::clone(&flag);
        let result = tokio::task::spawn_blocking(move || {
            compress_comics::compress(&run_path, &options, |_| {}, &run_flag)
        })
        .await;
        watcher.abort();
        let result = result.map_err(|error| ExecutionError::Failed(error.to_string()))?;

        let size = item.bytes;
        let report = match result {
            Ok(report) => report,
            Err(ComicError::Cancelled) => return Ok(ExecutionOutcome::Skipped),
            Err(ComicError::OutputExists(path)) => {
                let shown = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                return Ok(ExecutionOutcome::CompletedWithWarnings(vec![entry_error(
                    &item.entry,
                    format!("Not compressed: {shown} already exists."),
                    fm_operations::codes::entry_error::COMIC_OUTPUT_EXISTS,
                    &shown,
                )]));
            }
            Err(error) => {
                return Ok(ExecutionOutcome::CompletedWithWarnings(vec![
                    entry_error(
                        &item.entry,
                        format!("Not compressed: {error}."),
                        fm_operations::codes::entry_error::COMIC_NOT_COMPRESSED,
                        &name,
                    )
                    .with_param("reason", error),
                ]));
            }
        };

        if report.outcome == Outcome::SkippedBelowThreshold || report.output_path.is_none() {
            progress.report_bytes(size);
            return Ok(ExecutionOutcome::Completed);
        }
        let output = report
            .output_path
            .as_deref()
            .map(Location::from_native_path)
            .transpose()
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let overwrite = matches!(self.options.output, OutputMode::Overwrite { .. });
        let in_place = overwrite && output.as_ref() == Some(&location);
        let (created, backup) = if overwrite {
            let backup_name = format!("{stem}_original.{extension}");
            (
                if in_place { None } else { output },
                Some(sibling(&location, &backup_name)?),
            )
        } else {
            (output, None)
        };
        self.compressed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(CompressedComic {
                original: location,
                original_fingerprint,
                created,
                backup,
                in_place,
            });
        progress.report_bytes(size);
        Ok(ExecutionOutcome::Completed)
    }

    async fn undo_evidence(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        let comics: Vec<CompressedComic> = std::mem::take(
            &mut *self
                .compressed
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        );
        if comics.is_empty() {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::NOTHING_TO_UNDO,
                "No comic was compressed.",
            ));
        }
        let mut actions = Vec::new();
        for comic in comics.iter().rev() {
            let provider = self.providers.resolve(&comic.original)?;
            if let Some(created) = &comic.created {
                actions.push(UndoAction::RemoveCreated {
                    entries: vec![fingerprint(&provider, created, cancellation).await?],
                });
            }
            match &comic.backup {
                None => {}
                Some(backup) if comic.in_place => actions.push(UndoAction::RestoreContent {
                    current: fingerprint(&provider, &comic.original, cancellation).await?,
                    backup: backup.clone(),
                }),
                Some(backup) => actions.push(UndoAction::MoveBack {
                    original: comic.original.clone(),
                    original_fingerprint: comic.original_fingerprint.clone(),
                    current: fingerprint(&provider, backup, cancellation).await?,
                }),
            }
        }
        Ok(OperationUndo::available(UndoPlan { actions }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dto() -> ComicCompressionDto {
        ComicCompressionDto {
            quality: 80,
            target_height: 1800,
            max_dimension: 1200,
            resize_mode: ComicResizeModeDto::Height,
            format: ComicFormatDto::Webp,
            landscape: ComicLandscapeDto::Keep,
            skip_compression: false,
            min_savings: 5.0,
            output: ComicOutputDto::Copy,
            copy_naming: ComicCopyNamingDto::Optimized,
        }
    }

    #[test]
    fn copy_names_follow_the_library_rule() {
        let options = options_from_dto(&dto()).expect("valid");
        assert_eq!(
            copy_name(&options, "Book").as_deref(),
            Some("Book optimized_webp_q80.cbr")
        );
        let compressed = options_from_dto(&ComicCompressionDto {
            copy_naming: ComicCopyNamingDto::Compressed,
            ..dto()
        })
        .expect("valid");
        assert_eq!(
            copy_name(&compressed, "Book").as_deref(),
            Some("Book compressed_q80.cbr")
        );
    }

    #[test]
    fn overwrite_always_keeps_the_original() {
        let options = options_from_dto(&ComicCompressionDto {
            output: ComicOutputDto::Overwrite,
            ..dto()
        })
        .expect("valid");
        assert_eq!(options.output, OutputMode::Overwrite { backup: true });
        assert_eq!(copy_name(&options, "Book"), None);
    }

    #[test]
    fn out_of_range_options_are_rejected_before_any_file_is_touched() {
        for bad in [
            ComicCompressionDto {
                quality: 0,
                ..dto()
            },
            ComicCompressionDto {
                quality: 101,
                ..dto()
            },
            ComicCompressionDto {
                target_height: 0,
                ..dto()
            },
            ComicCompressionDto {
                max_dimension: 0,
                ..dto()
            },
            ComicCompressionDto {
                min_savings: -1.0,
                ..dto()
            },
            ComicCompressionDto {
                min_savings: f64::NAN,
                ..dto()
            },
        ] {
            assert!(options_from_dto(&bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn only_cbr_and_cbz_files_are_comics() {
        assert!(is_comic(Path::new("/books/a.cbz")));
        assert!(is_comic(Path::new("/books/a.CBR")));
        assert!(!is_comic(Path::new("/books/a.zip")));
        assert!(!is_comic(Path::new("/books/a.pdf")));
    }
}
