//! Audio tags (task 0538): reading them for the editor, rewriting them as a cancellable,
//! undoable operation, and saving the embedded cover as its own file.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use base64::Engine as _;
use fm_domain::{EntryKind, Location};
use fm_metadata::{AudioTagEdit, AudioTags, TagChange, apply_audio_edit, read_audio_tags};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationEntryError,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan,
};
use fm_transport_dto::{
    AudioTagChangesDto, AudioTagsDto, LocationDto, ReadAudioTagsRequestDto,
    StartOperationRequestDto,
};
use fm_vfs::{EntryRef, FileSystemProvider, ProviderCapabilities, ProviderRegistry, RemoveOptions};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::image_metadata_edit::{
    entry_of, read_all, replace_content, sibling, write_backup, write_new,
};
use crate::operations::operation_planner::fingerprint;
use crate::rejection::{Rejection, reason};

/// Largest audio file read or rewritten in memory.
const MAX_AUDIO_BYTES: u64 = 512 * 1024 * 1024;
const MAX_SOURCES: usize = 2_000;
const MAX_READ: usize = MAX_SOURCES;
const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;
const MAX_COVER_SUFFIX: u32 = 99;

fn invalid(message: impl Into<String>) -> ApplicationError {
    ApplicationError::InvalidRequest(message.into())
}

fn change<T: Clone>(set: &Option<T>, name: &str, cleared: &[String]) -> TagChange<T> {
    match set {
        Some(value) => TagChange::Set(value.clone()),
        None if cleared.iter().any(|field| field == name) => TagChange::Clear,
        None => TagChange::Keep,
    }
}

const FIELDS: [&str; 13] = [
    "title",
    "artist",
    "albumArtist",
    "album",
    "genre",
    "comment",
    "composer",
    "year",
    "track",
    "trackTotal",
    "disc",
    "discTotal",
    "cover",
];

fn edit_from_dto(dto: &AudioTagChangesDto) -> Result<AudioTagEdit, ApplicationError> {
    if let Some(unknown) = dto
        .clear_fields
        .iter()
        .find(|field| !FIELDS.contains(&field.as_str()))
    {
        return Err(invalid(format!("unknown audio tag field '{unknown}'")));
    }
    let cover = match &dto.cover_base64 {
        Some(text) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|_| invalid("the cover picture is not valid base64"))?;
            if bytes.len() > MAX_COVER_BYTES {
                return Err(invalid("the cover picture is larger than 10 MB"));
            }
            Some(bytes)
        }
        None => None,
    };
    let cleared = &dto.clear_fields;
    Ok(AudioTagEdit {
        title: change(&dto.title, "title", cleared),
        artist: change(&dto.artist, "artist", cleared),
        album_artist: change(&dto.album_artist, "albumArtist", cleared),
        album: change(&dto.album, "album", cleared),
        genre: change(&dto.genre, "genre", cleared),
        comment: change(&dto.comment, "comment", cleared),
        composer: change(&dto.composer, "composer", cleared),
        year: change(&dto.year, "year", cleared),
        track: change(&dto.track, "track", cleared),
        track_total: change(&dto.track_total, "trackTotal", cleared),
        disc: change(&dto.disc, "disc", cleared),
        disc_total: change(&dto.disc_total, "discTotal", cleared),
        cover: change(&cover, "cover", cleared),
    })
}

/// `own` wins over `common`, field by field.
fn merge(common: &AudioTagEdit, own: AudioTagEdit) -> AudioTagEdit {
    fn pick<T: Clone>(own: TagChange<T>, common: &TagChange<T>) -> TagChange<T> {
        match own {
            TagChange::Keep => common.clone(),
            change => change,
        }
    }
    AudioTagEdit {
        title: pick(own.title, &common.title),
        artist: pick(own.artist, &common.artist),
        album_artist: pick(own.album_artist, &common.album_artist),
        album: pick(own.album, &common.album),
        genre: pick(own.genre, &common.genre),
        comment: pick(own.comment, &common.comment),
        composer: pick(own.composer, &common.composer),
        year: pick(own.year, &common.year),
        track: pick(own.track, &common.track),
        track_total: pick(own.track_total, &common.track_total),
        disc: pick(own.disc, &common.disc),
        disc_total: pick(own.disc_total, &common.disc_total),
        cover: pick(own.cover, &common.cover),
    }
}

/// Builds the executor for a validated `editAudioTags` request.
pub(crate) fn plan_edit_audio_tags(
    providers: &ProviderRegistry,
    request: &StartOperationRequestDto,
) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
    let dto = request
        .audio_tag_edit
        .as_ref()
        .ok_or_else(|| invalid("editAudioTags requires audioTagEdit"))?;
    if request.sources.is_empty() || request.sources.len() > MAX_SOURCES {
        return Err(ApplicationError::from(
            Rejection::new(
                reason::SELECTION_SIZE,
                format!("editAudioTags needs between 1 and {MAX_SOURCES} files"),
            )
            .with("max", MAX_SOURCES),
        ));
    }
    if !dto.per_file.is_empty() && dto.per_file.len() != request.sources.len() {
        return Err(invalid("perFile needs one entry for every file"));
    }
    let common = edit_from_dto(&dto.common)?;
    let mut files = Vec::with_capacity(request.sources.len());
    for (index, source) in request.sources.iter().enumerate() {
        let location: Location = source.clone().into();
        providers
            .resolve(&location)?
            .capabilities_for(&location)?
            .require(ProviderCapabilities::WRITE)?;
        let edit = match dto.per_file.get(index) {
            Some(own) => merge(&common, edit_from_dto(own)?),
            None => common.clone(),
        };
        files.push((location, edit));
    }
    Ok(Arc::new(EditAudioTagsExecutor {
        providers: providers.clone(),
        files,
        backup: dto.backup_original,
        edited: Mutex::new(Vec::new()),
        temporary: Mutex::new(None),
    }))
}

struct EditAudioTagsExecutor {
    providers: ProviderRegistry,
    files: Vec<(Location, AudioTagEdit)>,
    backup: bool,
    edited: Mutex<Vec<(Location, Option<Location>)>>,
    temporary: Mutex<Option<Location>>,
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[async_trait]
impl OperationExecutor for EditAudioTagsExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::with_capacity(self.files.len());
        for (location, _) in &self.files {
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
        _operation: &Operation,
        item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let Some((_, edit)) = self
            .files
            .iter()
            .find(|(location, _)| *location == item.entry.location)
        else {
            return Err(ExecutionError::Failed(
                "the file is not part of the edit".into(),
            ));
        };
        let provider = self.providers.resolve(&item.entry.location)?;
        let size = provider
            .file_size(&item.entry, cancellation.clone())
            .await?;
        let refused = |message: String| {
            progress.report_bytes(size);
            Ok(ExecutionOutcome::CompletedWithWarnings(vec![
                OperationEntryError::new(item.entry.clone(), message)
                    .with_code(fm_operations::codes::entry_error::AUDIO_TAGS_NOT_WRITTEN),
            ]))
        };
        if size > MAX_AUDIO_BYTES {
            return refused("Not changed: the file is larger than 512 MB.".into());
        }
        let original = read_all(&provider, &item.entry, cancellation).await?;
        let (source, edit) = (original.clone(), edit.clone());
        let edited = tokio::task::spawn_blocking(move || apply_audio_edit(&source, &edit))
            .await
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let edited = match edited {
            Ok(bytes) => bytes,
            Err(error) => return refused(format!("Not changed: {error}.")),
        };
        if edited == original {
            progress.report_bytes(size);
            return Ok(ExecutionOutcome::Completed);
        }
        let backup = if self.backup {
            Some(write_backup(&provider, &item.entry.location, &original, cancellation).await?)
        } else {
            None
        };
        if let Err(error) = replace_content(
            &provider,
            &item.entry,
            &edited,
            &self.temporary,
            cancellation,
        )
        .await
        {
            if let Some(backup) = &backup {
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
            return Err(error);
        }
        lock(&self.edited).push((item.entry.location.clone(), backup));
        progress.report_bytes(size);
        Ok(ExecutionOutcome::Completed)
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
        let edited = lock(&self.edited).clone();
        if edited.is_empty() {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::NOTHING_TO_UNDO,
                "No file was changed.",
            ));
        }
        let mut actions = Vec::with_capacity(edited.len());
        for (location, backup) in edited {
            let Some(backup) = backup else {
                return Ok(OperationUndo::unavailable(
                    fm_operations::codes::undo::BACKUP_REQUIRED,
                    "Undo needs the backup copy; run the edit with \"keep original\" enabled.",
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

/// The whole of a file, or an error when it is too large to hold.
async fn content(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<(Arc<dyn FileSystemProvider>, Vec<u8>), ApplicationError> {
    let provider = providers.resolve(location)?;
    let cancellation = CancellationToken::new();
    let entry = entry_of(location);
    let size = provider.file_size(&entry, cancellation.clone()).await?;
    if size > MAX_AUDIO_BYTES {
        return Err(invalid("the file is larger than 512 MB"));
    }
    let bytes = read_all(&provider, &entry, &cancellation)
        .await
        .map_err(|_| ApplicationError::Internal)?;
    Ok((provider, bytes))
}

fn dto(location: LocationDto, tags: Option<AudioTags>) -> AudioTagsDto {
    let readable = tags.is_some();
    let tags = tags.unwrap_or_default();
    AudioTagsDto {
        location,
        readable,
        title: tags.title,
        artist: tags.artist,
        album_artist: tags.album_artist,
        album: tags.album,
        genre: tags.genre,
        comment: tags.comment,
        composer: tags.composer,
        year: tags.year,
        track: tags.track,
        track_total: tags.track_total,
        disc: tags.disc,
        disc_total: tags.disc_total,
        has_cover: tags.has_cover,
    }
}

/// Reads the tags of each file; one that cannot be read is marked, not fatal.
pub(crate) async fn read_tags(
    providers: &ProviderRegistry,
    request: ReadAudioTagsRequestDto,
) -> Result<Vec<AudioTagsDto>, ApplicationError> {
    if request.locations.len() > MAX_READ {
        return Err(invalid(format!("at most {MAX_READ} files at a time")));
    }
    let mut result = Vec::with_capacity(request.locations.len());
    for location in request.locations {
        let tags = match content(providers, &location.clone().into()).await {
            Ok((_, bytes)) => tokio::task::spawn_blocking(move || read_audio_tags(&bytes).ok())
                .await
                .map_err(|_| ApplicationError::Internal)?,
            Err(_) => None,
        };
        result.push(dto(location, tags));
    }
    Ok(result)
}

/// Saves the embedded cover beside the file, as a new file that replaces nothing.
pub(crate) async fn extract_cover(
    providers: &ProviderRegistry,
    location: LocationDto,
) -> Result<LocationDto, ApplicationError> {
    let location = Location::from(location);
    let (provider, bytes) = content(providers, &location).await?;
    let picture = fm_metadata::read_embedded_picture(&bytes).ok_or(ApplicationError::NotFound)?;
    let extension = if picture.starts_with(b"\x89PNG") {
        "png"
    } else {
        "jpg"
    };
    let name = location.name().unwrap_or_default();
    let stem = name
        .rsplit_once('.')
        .map_or(name.as_str(), |(stem, _)| stem);
    for suffix in 1..=MAX_COVER_SUFFIX {
        let numbered = if suffix == 1 {
            format!("{stem} cover.{extension}")
        } else {
            format!("{stem} cover {suffix}.{extension}")
        };
        let target =
            sibling(&location, &numbered).map_err(|_| invalid("the file has no folder"))?;
        match write_new(&provider, &target, &picture, &CancellationToken::new()).await {
            Ok(()) => return Ok(target.into()),
            Err(ExecutionError::Provider(fm_vfs::VfsError::AlreadyExists { .. })) => {}
            Err(_) => return Err(ApplicationError::Internal),
        }
    }
    Err(invalid("too many cover pictures already exist"))
}
