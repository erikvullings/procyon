//! Notes (task 0337): plain Markdown files in one folder the person chooses, so Obsidian or any
//! editor can open the same folder. `NotesService` owns the notes folder setting, turns terminal
//! assistant sessions into draft notes, searches notes (semantically when the folder is indexed,
//! by text otherwise) and reads them inside the folder only. It never writes a note: new notes
//! are created through the operation engine and changes saved through the editor, both after the
//! person reviews them. The one exception is `SessionRecords` (task 0358): when the person turns
//! session records on, it writes summaries of assistant sessions to `sessions/*.md`, nothing else.

mod capture;
mod format;
mod index;
mod links;
mod rename;
pub(crate) mod rename_executor;
mod search;
mod semantic;
mod sessions;
mod store;
mod tools;
mod write;

use std::sync::{Arc, Mutex};

use chrono::Utc;
use fm_domain::Location;
use fm_settings::{NotesPreferences, Settings, SettingsStore};
use fm_transport_dto::{
    ChatFailureDto, DraftNoteRequestDto, NoteDraftDto, NoteHitDto, NotesSearchResultDto,
    NotesSearchStrategyDto, NotesSetupDto, SearchNotesRequestDto,
};
use fm_transport_dto::{NoteListDto, NoteListEntryDto};
use fm_vfs::ProviderRegistry;
use tokio_util::sync::CancellationToken;

use crate::agent::chat_generator::ChatGenerator;
use crate::error::ApplicationError;
use crate::rejection::{Rejection, reason};

use self::capture::{CaptureInput, draft_note};
pub(crate) use self::rename::NoteRenamePlan;
pub(crate) use self::search::SemanticNotes;
use self::search::{DEFAULT_HITS, SearchStrategy, search_notes};
pub(crate) use self::semantic::KnowledgeNotesIndex;
pub(crate) use self::sessions::{SessionHost, SessionRecord, SessionRecords, touched_paths};
/// Test helpers for other modules: the local provider and a canonical folder location.
#[cfg(test)]
pub(crate) use self::store::tests::{location_of as test_location, registry as test_registry};
pub(crate) use self::store::{MAX_NOTE_BYTES, NotesError, NotesStore, name_taken};
pub(crate) use self::tools::AssistantNotes;
pub(crate) use self::write::NoteTarget;

/// Name of the suggested notes folder.
const SUGGESTED_FOLDER_NAME: &str = "Procyon Notes";
/// Longest search query, in characters.
const MAX_QUERY_CHARS: usize = 500;

/// The notes capability.
pub(crate) struct NotesService {
    providers: ProviderRegistry,
    settings: Arc<Mutex<Settings>>,
    settings_store: SettingsStore,
    suggested_root: Option<Location>,
    /// The links of the notes, re-read when a note's size or modification time changes.
    link_index: tokio::sync::Mutex<index::LinkIndex>,
    /// Keeps two captures or daily notes from writing over each other.
    writing: tokio::sync::Mutex<()>,
}

impl NotesService {
    /// `suggested_root` is what setup offers; a server host passes `None` and guesses nothing.
    pub(crate) fn new(
        providers: ProviderRegistry,
        settings: Arc<Mutex<Settings>>,
        settings_store: SettingsStore,
        suggested_root: Option<Location>,
    ) -> Self {
        Self {
            providers,
            settings,
            settings_store,
            suggested_root,
            link_index: tokio::sync::Mutex::default(),
            writing: tokio::sync::Mutex::default(),
        }
    }

    /// The desktop suggestion: `Procyon Notes` in the documents folder, else in the home folder.
    pub(crate) fn desktop_suggested_root() -> Option<Location> {
        let parent = dirs::document_dir().or_else(dirs::home_dir)?;
        Location::from_native_path(&parent.join(SUGGESTED_FOLDER_NAME)).ok()
    }

    /// The configured notes folder.
    pub(crate) fn root(&self) -> Option<Location> {
        self.settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .notes_root
            .clone()
    }

    /// Where notes live, whether that folder exists, and what setup suggests.
    pub(crate) async fn setup(&self) -> NotesSetupDto {
        let root = self.root();
        let root_exists = match &root {
            Some(root) => NotesStore::open(&self.providers, root).await.is_ok(),
            None => false,
        };
        NotesSetupDto {
            root: root.map(Into::into),
            root_exists,
            suggested_root: self.suggested_root.clone().map(Into::into),
        }
    }

    /// Stores an existing folder as the notes folder. Files are never moved.
    pub(crate) async fn set_root(&self, location: Location) -> Result<NotesSetupDto, NotesError> {
        NotesStore::open(&self.providers, &location).await?;
        {
            let mut settings = self
                .settings
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut changed = settings.clone();
            changed.notes_root = Some(location);
            self.settings_store
                .save(&changed)
                .map_err(|_| NotesError::RootUnavailable)?;
            *settings = changed;
        }
        Ok(self.setup().await)
    }

    /// The notes folder, opened.
    pub(crate) async fn store(&self) -> Result<NotesStore, NotesError> {
        let root = self.root().ok_or(NotesError::NotConfigured)?;
        NotesStore::open(&self.providers, &root).await
    }

    /// Every note in the folder, the most recently changed first.
    pub(crate) async fn list(&self, store: &NotesStore) -> NoteListDto {
        let mut files = store.walk(&CancellationToken::new()).await;
        let truncated = files.len() >= store::MAX_WALK_FILES;
        files.sort_by_key(|file| std::cmp::Reverse(file.modified));
        NoteListDto {
            notes: files
                .into_iter()
                .map(|file| NoteListEntryDto {
                    location: file.location.into(),
                    path: file.path,
                    modified_at: file.modified.map(|time| time.timestamp_millis()),
                })
                .collect(),
            truncated,
        }
    }

    /// Searches notes; `semantic` is the folder's index when the caller may use it.
    pub(crate) async fn search(
        &self,
        store: &NotesStore,
        semantic: Option<&dyn SemanticNotes>,
        request: &SearchNotesRequestDto,
    ) -> NotesSearchResultDto {
        let query: String = request.query.trim().chars().take(MAX_QUERY_CHARS).collect();
        let limit = request.limit.map_or(DEFAULT_HITS, |limit| {
            usize::try_from(limit).unwrap_or(DEFAULT_HITS)
        });
        let (strategy, hits) =
            search_notes(store, semantic, &query, limit, &CancellationToken::new()).await;
        NotesSearchResultDto {
            strategy: match strategy {
                SearchStrategy::Semantic => NotesSearchStrategyDto::Semantic,
                SearchStrategy::Text => NotesSearchStrategyDto::Text,
            },
            hits: hits
                .into_iter()
                .map(|hit| NoteHitDto {
                    location: hit.location.into(),
                    path: hit.path,
                    title: hit.title,
                    tags: hit.tags,
                    snippet: hit.snippet,
                    score: hit.score,
                })
                .collect(),
        }
    }

    /// Daily note, quick capture and attachment settings.
    pub(crate) fn preferences(&self) -> NotesPreferences {
        self.settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .notes_preferences
            .clone()
    }

    /// Stores the preferences after checking that every path stays inside the notes folder.
    pub(crate) fn set_preferences(
        &self,
        preferences: NotesPreferences,
    ) -> Result<NotesPreferences, NotesError> {
        let preferences = write::validate_preferences(preferences)?;
        let mut settings = self
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut changed = settings.clone();
        changed.notes_preferences = preferences.clone();
        self.settings_store
            .save(&changed)
            .map_err(|_| NotesError::RootUnavailable)?;
        *settings = changed;
        Ok(preferences)
    }

    /// The notes that link to the note at `location`; `None` for a file that is not a note here.
    pub(crate) async fn backlinks(
        &self,
        location: &Location,
    ) -> Result<Option<(String, Vec<index::Backlink>, bool)>, NotesError> {
        let store = self.store().await?;
        let Some(path) = store.path_of(location).await else {
            return Ok(None);
        };
        let mut index = self.link_index.lock().await;
        index.refresh(&store).await;
        let links = index.backlinks(&path);
        Ok(Some((path, links, index.truncated())))
    }

    /// What renaming or moving the note at `from` to `to` changes.
    pub(crate) async fn plan_rename(
        &self,
        from: &Location,
        to: &Location,
    ) -> Result<NoteRenamePlan, NotesError> {
        rename::plan_rename(&self.store().await?, from, to).await
    }

    /// Opens today's note, creating it when missing.
    pub(crate) async fn daily_note(
        &self,
        date: Option<&str>,
    ) -> Result<write::NoteTarget, NotesError> {
        let store = self.store().await?;
        let (date, time) = local_day(date)?;
        let _writing = self.writing.lock().await;
        write::daily_note(&store, &self.preferences(), date, &time).await
    }

    /// Appends a line to the inbox or today's note.
    pub(crate) async fn capture(
        &self,
        date: Option<&str>,
        text: &str,
    ) -> Result<write::NoteTarget, NotesError> {
        let store = self.store().await?;
        let (date, time) = local_day(date)?;
        let _writing = self.writing.lock().await;
        write::capture(&store, &self.preferences(), date, &time, text).await
    }

    /// Saves a pasted image beside the note; returns its location and the Markdown for it.
    pub(crate) async fn save_attachment(
        &self,
        note: &Location,
        data_base64: &str,
    ) -> Result<(Location, String), NotesError> {
        use base64::Engine as _;
        // Refused before decoding, so an oversized paste is not held twice.
        if data_base64.len() > write::MAX_ATTACHMENT_BYTES.div_ceil(3) * 4 {
            return Err(NotesError::InvalidImage);
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data_base64)
            .map_err(|_| NotesError::InvalidImage)?;
        let store = self.store().await?;
        write::save_attachment(
            &store,
            &self.preferences(),
            note,
            &bytes,
            chrono::Local::now(),
        )
        .await
    }

    /// Drafts a note from a terminal assistant session for the person to review.
    pub(crate) async fn draft(
        &self,
        generator: &impl ChatGenerator,
        conversation: String,
        request: DraftNoteRequestDto,
    ) -> Result<NoteDraftDto, ChatFailureDto> {
        draft_note(
            generator,
            CaptureInput {
                conversation,
                blocks: request.blocks,
                working_directory: request.working_directory,
                shell: request.shell,
                host: request.host,
                title_hint: request.title_hint,
                now: Utc::now(),
            },
        )
        .await
    }
}

/// The person's day (`YYYY-MM-DD`, else the host's) and the host's time.
fn local_day(date: Option<&str>) -> Result<(chrono::NaiveDate, String), NotesError> {
    let now = chrono::Local::now();
    let day = match date {
        Some(text) => chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .map_err(|_| NotesError::InvalidName(text.to_owned()))?,
        None => now.date_naive(),
    };
    Ok((day, now.format("%H:%M").to_string()))
}

/// A notes failure as a rejection the client localises.
pub(crate) fn notes_error(error: NotesError) -> ApplicationError {
    let rejection = match &error {
        NotesError::NotConfigured => {
            Rejection::new(reason::NOTES_NOT_CONFIGURED, error.to_string())
        }
        NotesError::RootUnavailable => {
            Rejection::new(reason::NOTES_ROOT_UNAVAILABLE, error.to_string())
        }
        NotesError::NotAvailable(path) => {
            Rejection::new(reason::NOTES_PATH_UNAVAILABLE, error.to_string()).with("path", path)
        }
        NotesError::NotText(path) => {
            Rejection::new(reason::NOTES_NOT_TEXT, error.to_string()).with("path", path)
        }
        NotesError::Exists(path) => {
            Rejection::new(reason::NOTES_EXISTS, error.to_string()).with("path", path)
        }
        NotesError::InvalidName(path) => {
            Rejection::new(reason::NOTES_INVALID_NAME, error.to_string()).with("path", path)
        }
        NotesError::Changed => Rejection::new(reason::NOTES_CHANGED, error.to_string()),
        NotesError::TooMany => Rejection::new(reason::NOTES_TOO_MANY, error.to_string()),
        NotesError::InvalidImage => Rejection::new(reason::NOTES_INVALID_IMAGE, error.to_string()),
        NotesError::Empty => Rejection::new(reason::NOTES_EMPTY, error.to_string()),
        NotesError::WriteFailed(path) => {
            Rejection::new(reason::NOTES_WRITE_FAILED, error.to_string()).with("path", path)
        }
    };
    ApplicationError::from(rejection)
}

#[cfg(test)]
mod tests;
