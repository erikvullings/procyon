//! Lessons the assistants learn (task 0410): one-line hints kept as Markdown notes in `lessons/` of
//! the notes folder, given back to the model at turn start, and scored on the turns they were
//! given to. The pure logic (the lesson model, trigger detection, argument filtering, the
//! reflection prompt, duplicates, ranking and the scoring rules) is in [`sendril_agent`]; this module
//! is the host side: where lessons are stored, when they are learned, and how they reach a turn.
//!
//! # Opt-in
//!
//! Like session records (task 0358), the writer is off by default (`agent_lessons`). While it is
//! off nothing is written, no model is asked and no hint is injected; the person can still list,
//! retire and delete what is in the folder. Without a notes folder there is nothing to do either.
//!
//! # Triggers
//!
//! * **Recovery.** After a turn, [`detect_recoveries`] finds tools that failed and then worked.
//!   For each (at most [`MAX_REFLECTIONS`] per turn) the chat role's model is asked, in a side
//!   call, for a `{ when, do, tool? }` lesson. It sees only a [`ReflectionRequest`]: no field of it
//!   can hold a tool result or file content. The work runs in the background, after the turn's
//!   result has gone to the person, and a failure is logged and forgotten. The reply is read as a
//!   JSON object (the schema goes in the prompt, the text-protocol path of task 0368, because the
//!   [`SideModel`] seam takes text) and must fit [`LessonDraft`]; anything else is no lesson.
//! * **Explicit.** "Remember this" ([`Lessons::remember`]) turns the person's words into an
//!   `active`, `person` lesson with the same side call. With no model to ask (no chat role, the
//!   call failed) the lesson is made from the person's words directly: they become the `do` text.
//!
//! # Injection
//!
//! [`LessonsHook`] is an `OnPrompt` hook: it ranks the active lessons by tool overlap with the
//! session's registry and by relevance to the prompt, and hands the best few to the model as a note
//! framed as hints. Relevance is the keyword overlap of [`sendril_agent::lessons::select_lessons`]; the notes
//! semantic search is deliberately not asked, because scoring a handful of one-line lessons is not
//! worth starting a semantic worker for a chat turn.
//!
//! # Scoring
//!
//! At turn end the injected lessons are scored from the turn's signals, the baseline of each tool
//! is fed from turns that had no lesson of that tool, lessons doing worse than their tool's
//! baseline are retired, and the cap on active lessons is enforced. The per-tool baselines are a
//! small versioned JSON file in the app data folder; the lesson statistics live in the notes'
//! front matter, so editing a note edits the lesson.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_settings::Settings;
use fm_transport_dto::{
    AgentLessonDto, AgentLessonSourceDto, AgentLessonStatusDto, AgentLessonsDto,
};
use fm_vfs::{CopyCommitOptions, EntryRef, RemoveOptions, VfsError, WriteOptions};
use sendril_agent::lessons::{
    Candidate, DEFAULT_MAX_ACTIVE, InjectionBudget, Lesson, LessonDraft, LessonSource,
    LessonStatus, Recovery, RecoveryInput, RecoveryOutcome, ReflectionRequest, RetirementPolicy,
    ToolBaseline, detect_recoveries, enforce_cap, find_duplicate, lesson_draft_schema, merge,
    record_outcome, retire_if_worse, select_lessons, slug,
};
use sendril_agent::output::extract_json_object;
use sendril_agent::{
    CallOutcome, CallReport, Hook, HookError, OnPrompt, SideModel, SideModelError, TurnSignal,
    redact_secrets,
};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt as _;
use tokio_util::sync::CancellationToken;

use crate::agent::chat_generator::ChatGenerator;
use crate::agent::notes::{NotesError, NotesStore};
use crate::error::ApplicationError;
use crate::rejection::{Rejection, reason};

/// The folder of the notes folder the lessons live in.
pub(crate) const LESSONS_FOLDER: &str = "lessons";
/// The baselines' file name inside the app data folder.
pub(crate) const BASELINES_FILE: &str = "agent-lesson-baselines.json";
/// The format of the baselines file; a newer one is left alone.
const BASELINES_VERSION: u32 = 1;
/// Most recoveries of one turn that are reflected on.
pub(crate) const MAX_REFLECTIONS: usize = 2;
/// Most tools whose baseline is kept.
const MAX_BASELINE_TOOLS: usize = 256;
/// What the lesson of a "Remember this" without a model says it applies to.
const PERSON_WHEN: &str = "the person asked to remember this";

/// Why a lesson could not be learned, read or changed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LessonsError {
    /// Learning lessons is off.
    #[error("learning lessons is off")]
    Disabled,
    /// The notes folder cannot be used.
    #[error(transparent)]
    Notes(#[from] NotesError),
    /// No lesson has that id.
    #[error("there is no lesson `{0}`")]
    NotFound(String),
    /// "Remember this" without words.
    #[error("a lesson needs words")]
    EmptyWords,
    /// The lesson's file could not be written or removed.
    #[error("the lesson could not be stored: {0}")]
    Storage(String),
}

/// A lesson failure as a rejection the client localises.
pub(crate) fn lessons_error(error: LessonsError) -> ApplicationError {
    let rejection = match &error {
        LessonsError::Disabled => Rejection::new(reason::LESSONS_DISABLED, error.to_string()),
        LessonsError::NotFound(id) => {
            Rejection::new(reason::LESSON_NOT_FOUND, error.to_string()).with("id", id)
        }
        LessonsError::EmptyWords => Rejection::new(reason::LESSON_WORDS_EMPTY, error.to_string()),
        LessonsError::Storage(_) => {
            Rejection::new(reason::NOTES_ROOT_UNAVAILABLE, error.to_string())
        }
        LessonsError::Notes(notes) => return crate::agent::notes::notes_error(notes.clone()),
    };
    ApplicationError::from(rejection)
}

/// A lesson with where it is stored.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StoredLesson {
    /// The file name without `.md`.
    pub(crate) id: String,
    /// The path inside the notes folder.
    pub(crate) path: String,
    pub(crate) location: Location,
    pub(crate) lesson: Lesson,
}

impl StoredLesson {
    pub(crate) fn to_dto(&self) -> AgentLessonDto {
        let lesson = &self.lesson;
        AgentLessonDto {
            id: self.id.clone(),
            path: self.path.clone(),
            when: lesson.when.clone(),
            do_: lesson.do_.clone(),
            tool: lesson.tool.clone(),
            status: match lesson.status {
                LessonStatus::Proposed => AgentLessonStatusDto::Proposed,
                LessonStatus::Active => AgentLessonStatusDto::Active,
                LessonStatus::Retired => AgentLessonStatusDto::Retired,
            },
            source: match lesson.source {
                LessonSource::Recovery => AgentLessonSourceDto::Recovery,
                LessonSource::Person => AgentLessonSourceDto::Person,
            },
            created: lesson.created.clone(),
            uses: lesson.uses,
            successes: lesson.successes,
        }
    }
}

/// What storing a lesson did.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Stored {
    /// A new file.
    Added(StoredLesson),
    /// The lesson duplicated an existing one; this is that one after the merge.
    Merged(StoredLesson),
}

impl Stored {
    pub(crate) fn into_lesson(self) -> StoredLesson {
        match self {
            Self::Added(stored) | Self::Merged(stored) => stored,
        }
    }
}

/// The success rates of turns without a lesson: one per tool plus one for lessons about no tool.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct BaselineDocument {
    version: u32,
    general: ToolBaseline,
    tools: BTreeMap<String, ToolBaseline>,
}

/// The baselines file.
struct Baselines {
    path: PathBuf,
    /// Serialises the read-modify-write of this process.
    write: Mutex<()>,
}

impl Baselines {
    fn load(&self) -> Option<BaselineDocument> {
        let Ok(json) = std::fs::read_to_string(&self.path) else {
            return Some(BaselineDocument::default());
        };
        // A file that is not ours, or damaged, is replaced rather than kept forever.
        let Ok(document) = serde_json::from_str::<BaselineDocument>(&json) else {
            return Some(BaselineDocument::default());
        };
        match document.version {
            BASELINES_VERSION => Some(document),
            version if version > BASELINES_VERSION => None,
            _ => Some(BaselineDocument::default()),
        }
    }

    /// Reads the file, lets `update` change it, writes it back (temporary file, then rename); the
    /// document as it was written. `None` when the file is from a newer version (left alone) or
    /// could not be written.
    fn update(&self, update: impl FnOnce(&mut BaselineDocument)) -> Option<BaselineDocument> {
        let _write = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let mut document = self.load()?;
        document.version = BASELINES_VERSION;
        update(&mut document);
        let write = || -> std::io::Result<()> {
            if let Some(parent) = self.path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let temporary = self.path.with_extension("json.tmp");
            std::fs::write(&temporary, serde_json::to_vec(&document)?)?;
            std::fs::rename(&temporary, &self.path)
        };
        match write() {
            Ok(()) => Some(document),
            Err(error) => {
                tracing::warn!(%error, "the lesson baselines could not be saved");
                None
            }
        }
    }
}

/// The settings a request reads when it needs them.
struct Config {
    root: Option<Location>,
    enabled: bool,
    auto_activate: bool,
}

/// The lessons capability: the notes `lessons/`, the baselines, and the side model that writes
/// lessons. Owned by the service for its whole life; a request borrows it through
/// `AgentTooling` while the setting is on.
pub(crate) struct Lessons {
    providers: fm_vfs::ProviderRegistry,
    settings: Arc<Mutex<Settings>>,
    baselines: Baselines,
    model: Option<Arc<dyn SideModel>>,
    /// Serialises the read-modify-write of the lesson files of this process.
    io: tokio::sync::Mutex<()>,
    /// Background work not yet finished.
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// Whether deleted lessons go to the trash (tests turn it off, not to fill the real trash).
    use_trash: bool,
}

impl Lessons {
    /// The capability over the notes folder of `settings`, with baselines in `data_directory`, and
    /// `model` for the side calls (`None`: lessons are only made from the person's words).
    pub(crate) fn new(
        providers: fm_vfs::ProviderRegistry,
        settings: Arc<Mutex<Settings>>,
        data_directory: &std::path::Path,
        model: Option<Arc<dyn SideModel>>,
    ) -> Self {
        Self {
            providers,
            settings,
            baselines: Baselines {
                path: data_directory.join(BASELINES_FILE),
                write: Mutex::new(()),
            },
            model,
            io: tokio::sync::Mutex::new(()),
            tasks: Mutex::new(Vec::new()),
            use_trash: true,
        }
    }

    /// Deletes lessons outright instead of to the trash.
    #[cfg(test)]
    pub(crate) fn without_trash(mut self) -> Self {
        self.use_trash = false;
        self
    }

    fn config(&self) -> Config {
        let settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        Config {
            root: settings.notes_root.clone(),
            enabled: settings.agent_lessons,
            auto_activate: settings.agent_lessons_auto_activate,
        }
    }

    /// Whether the person turned learning lessons on and a notes folder is set.
    pub(crate) fn enabled(&self) -> bool {
        let config = self.config();
        config.enabled && config.root.is_some()
    }

    /// Whether the setting is on, whatever the notes folder.
    pub(crate) fn setting_on(&self) -> bool {
        self.config().enabled
    }

    /// Whether a notes folder is set.
    pub(crate) fn notes_configured(&self) -> bool {
        self.config().root.is_some()
    }

    fn today() -> String {
        chrono::Utc::now().format("%Y-%m-%d").to_string()
    }

    // ---- storage ---------------------------------------------------------------------------

    async fn open(&self) -> Result<NotesStore, LessonsError> {
        let root = self.config().root.ok_or(NotesError::NotConfigured)?;
        Ok(NotesStore::open(&self.providers, &root).await?)
    }

    /// Every lesson in the folder, newest first. A note that does not parse as a lesson is left
    /// alone and not listed.
    pub(crate) async fn list(&self) -> Result<Vec<StoredLesson>, LessonsError> {
        let store = self.open().await?;
        Ok(load(&store).await)
    }

    /// Stores a new lesson, or merges it into the lesson it duplicates (retired lessons count, so
    /// a lesson that was retired is not learned again; a lesson from the person reactivates it).
    /// Then the cap on active lessons is enforced.
    pub(crate) async fn store(&self, new: Lesson) -> Result<Stored, LessonsError> {
        let _io = self.io.lock().await;
        let store = self.open().await?;
        let stored = load(&store).await;
        let lessons: Vec<Lesson> = stored.iter().map(|item| item.lesson.clone()).collect();
        let outcome = if let Some(index) = find_duplicate(&lessons, &new) {
            let existing = &stored[index];
            let mut merged = merge(&existing.lesson, &new);
            if new.source == LessonSource::Person && merged.status == LessonStatus::Retired {
                merged.status = LessonStatus::Active;
            }
            let item = StoredLesson {
                lesson: merged,
                ..existing.clone()
            };
            if item.lesson != existing.lesson {
                self.write_existing(&store, &item).await?;
            }
            Stored::Merged(item)
        } else {
            let taken: BTreeSet<&str> = stored.iter().map(|item| item.id.as_str()).collect();
            let id = unique_slug(&taken, &new);
            Stored::Added(self.write_new(&store, &id, new).await?)
        };
        self.apply_cap(&store).await;
        Ok(outcome)
    }

    /// Sets the status of one lesson.
    pub(crate) async fn set_status(
        &self,
        id: &str,
        status: LessonStatus,
    ) -> Result<StoredLesson, LessonsError> {
        let _io = self.io.lock().await;
        let store = self.open().await?;
        let mut item = find(&load(&store).await, id)?;
        if item.lesson.status != status {
            item.lesson.status = status;
            self.write_existing(&store, &item).await?;
        }
        Ok(item)
    }

    /// Deletes one lesson's note (to the trash).
    pub(crate) async fn delete(&self, id: &str) -> Result<(), LessonsError> {
        let _io = self.io.lock().await;
        let store = self.open().await?;
        let item = find(&load(&store).await, id)?;
        let provider = self
            .providers
            .resolve(store.root())
            .map_err(|_| NotesError::RootUnavailable)?;
        provider
            .remove(
                &EntryRef {
                    id: EntryId::new(),
                    location: item.location,
                },
                RemoveOptions {
                    recursive: false,
                    use_trash: self.use_trash,
                },
                CancellationToken::new(),
            )
            .await
            .map_err(|error| LessonsError::Storage(error.to_string()))
    }

    /// Retires the least-used active lessons beyond the cap.
    async fn apply_cap(&self, store: &NotesStore) {
        let mut stored = load(store).await;
        let mut lessons: Vec<Lesson> = stored.iter().map(|item| item.lesson.clone()).collect();
        for index in enforce_cap(&mut lessons, DEFAULT_MAX_ACTIVE) {
            stored[index].lesson = lessons[index].clone();
            if let Err(error) = self.write_existing(store, &stored[index]).await {
                tracing::warn!(%error, "a lesson over the cap could not be retired");
            }
        }
    }

    async fn lessons_folder(&self, store: &NotesStore) -> Result<Location, LessonsError> {
        if let Some(folder) = store.folder(LESSONS_FOLDER).await {
            return Ok(folder);
        }
        let provider = self
            .providers
            .resolve(store.root())
            .map_err(|_| NotesError::RootUnavailable)?;
        provider
            .create_directory(store.root(), LESSONS_FOLDER, CancellationToken::new())
            .await
            .map(|entry| entry.location)
            .map_err(|error| LessonsError::Storage(error.to_string()))
    }

    /// Writes a lesson as a file that does not exist yet: a temporary file, then a rename that
    /// refuses to replace anything.
    async fn write_new(
        &self,
        store: &NotesStore,
        id: &str,
        lesson: Lesson,
    ) -> Result<StoredLesson, LessonsError> {
        let folder = self.lessons_folder(store).await?;
        let file_name = format!("{id}.md");
        let destination = folder
            .join(&file_name)
            .map_err(|error| LessonsError::Storage(error.to_string()))?;
        let temporary = self
            .write_temporary(store, &folder, &file_name, &lesson.to_markdown())
            .await?;
        let provider = self
            .providers
            .resolve(store.root())
            .map_err(|_| NotesError::RootUnavailable)?;
        let entry = EntryRef {
            id: EntryId::new(),
            location: temporary.clone(),
        };
        if let Err(error) = provider
            .rename(&entry, &destination, CancellationToken::new())
            .await
        {
            discard(&*provider, &temporary).await;
            return Err(LessonsError::Storage(error.to_string()));
        }
        Ok(StoredLesson {
            id: id.to_owned(),
            path: format!("{LESSONS_FOLDER}/{file_name}"),
            location: destination,
            lesson,
        })
    }

    /// Rewrites the lesson of an existing file: the front matter is replaced, whatever the person
    /// wrote below it is kept. A temporary file is published over the old one in one step; a
    /// provider that cannot do that gets a direct overwrite.
    async fn write_existing(
        &self,
        store: &NotesStore,
        item: &StoredLesson,
    ) -> Result<(), LessonsError> {
        let folder = self.lessons_folder(store).await?;
        let provider = self
            .providers
            .resolve(store.root())
            .map_err(|_| NotesError::RootUnavailable)?;
        let old = store
            .read(&item.path)
            .await
            .map(|note| note.text)
            .unwrap_or_default();
        let text = replace_front_matter(&old, &item.lesson.to_markdown());
        let file_name = format!("{}.md", item.id);
        let temporary = self
            .write_temporary(store, &folder, &file_name, &text)
            .await?;
        let entry = EntryRef {
            id: EntryId::new(),
            location: temporary.clone(),
        };
        let published = provider
            .commit_copy(
                &entry,
                &temporary,
                &item.location,
                CopyCommitOptions {
                    overwrite: true,
                    preserve_metadata: false,
                },
                CancellationToken::new(),
            )
            .await;
        match published {
            Ok(_) => Ok(()),
            Err(VfsError::UnsupportedCapability { .. }) => {
                discard(&*provider, &temporary).await;
                let mut stream = provider
                    .open_write(
                        &item.location,
                        WriteOptions {
                            overwrite: true,
                            ..Default::default()
                        },
                        CancellationToken::new(),
                    )
                    .await
                    .map_err(|error| LessonsError::Storage(error.to_string()))?;
                stream
                    .write_all(text.as_bytes())
                    .await
                    .map_err(|error| LessonsError::Storage(error.to_string()))?;
                stream
                    .shutdown()
                    .await
                    .map_err(|error| LessonsError::Storage(error.to_string()))
            }
            Err(error) => {
                discard(&*provider, &temporary).await;
                Err(LessonsError::Storage(error.to_string()))
            }
        }
    }

    async fn write_temporary(
        &self,
        store: &NotesStore,
        folder: &Location,
        file_name: &str,
        text: &str,
    ) -> Result<Location, LessonsError> {
        let provider = self
            .providers
            .resolve(store.root())
            .map_err(|_| NotesError::RootUnavailable)?;
        let temporary = folder
            .join(&format!("{file_name}.tmp"))
            .map_err(|error| LessonsError::Storage(error.to_string()))?;
        let storage = |error: &dyn std::fmt::Display| LessonsError::Storage(error.to_string());
        let mut stream = provider
            .open_write(
                &temporary,
                WriteOptions {
                    overwrite: true,
                    ..Default::default()
                },
                CancellationToken::new(),
            )
            .await
            .map_err(|error| storage(&error))?;
        stream
            .write_all(text.as_bytes())
            .await
            .map_err(|error| storage(&error))?;
        stream.shutdown().await.map_err(|error| storage(&error))?;
        Ok(temporary)
    }

    // ---- learning --------------------------------------------------------------------------

    /// Asks the side model for a lesson. `None` when there is no model, the call failed or its
    /// answer is not a lesson; the reason is logged.
    async fn draft(&self, request: &ReflectionRequest) -> Option<LessonDraft> {
        let model = self.model.as_ref()?;
        let prompt = request.prompt();
        let system = format!(
            "{}\n\nReply with one JSON object and nothing else, matching this JSON Schema:\n{}",
            prompt.system,
            lesson_draft_schema()
        );
        let reply = match model.complete(&system, &prompt.user).await {
            Ok(reply) => reply,
            Err(error) => {
                tracing::debug!(%error, "the model could not write a lesson");
                return None;
            }
        };
        let Some(object) = extract_json_object(&reply) else {
            tracing::debug!("the model's lesson was not a JSON object");
            return None;
        };
        match serde_json::from_value::<LessonDraft>(object) {
            Ok(mut draft) => {
                // The model saw no secrets, but it may still make some up from what it knows.
                draft.when = redact_secrets(&draft.when);
                draft.do_ = redact_secrets(&draft.do_);
                Some(draft)
            }
            Err(error) => {
                tracing::debug!(%error, "the model's lesson did not fit the schema");
                None
            }
        }
    }

    /// Learns one lesson from a recovery: a side call, then storing it as `proposed` (`active`
    /// with the setting). Best effort: nothing is returned for the caller to handle.
    async fn learn_from_recovery(&self, recovery: &Recovery) {
        let config = self.config();
        if !config.enabled {
            return;
        }
        let request = ReflectionRequest::from_recovery(recovery);
        let Some(draft) = self.draft(&request).await else {
            return;
        };
        let status = if config.auto_activate {
            LessonStatus::Active
        } else {
            LessonStatus::Proposed
        };
        let lesson = match draft.into_lesson(
            Some(&recovery.tool),
            LessonSource::Recovery,
            status,
            &Self::today(),
        ) {
            Ok(lesson) => lesson,
            Err(error) => {
                tracing::debug!(%error, "the model's lesson was empty");
                return;
            }
        };
        if let Err(error) = self.store(lesson).await {
            tracing::warn!(%error, "a learned lesson could not be stored");
        }
    }

    /// "Remember this": an `active` lesson in the person's words about `tool`, if any.
    pub(crate) async fn remember(
        &self,
        tool: Option<&str>,
        words: &str,
    ) -> Result<Stored, LessonsError> {
        if !self.enabled() {
            return Err(LessonsError::Disabled);
        }
        let words = words.trim();
        if words.is_empty() {
            return Err(LessonsError::EmptyWords);
        }
        let tool = tool.map(str::trim).filter(|tool| !tool.is_empty());
        let draft = match self.draft(&ReflectionRequest::explicit(tool, words)).await {
            Some(draft) => draft,
            // No model to ask: the person's words are the lesson.
            None => LessonDraft {
                when: PERSON_WHEN.to_owned(),
                do_: words.to_owned(),
                tool: tool.map(str::to_owned),
            },
        };
        let lesson = draft
            .into_lesson(
                tool,
                LessonSource::Person,
                LessonStatus::Active,
                &Self::today(),
            )
            .map_err(|_| LessonsError::EmptyWords)?;
        self.store(lesson).await
    }

    // ---- turns -----------------------------------------------------------------------------

    /// The hook for one turn, or `None` while learning is off. `tool_names` are the tools of the
    /// session's registry.
    pub(crate) async fn begin_turn(&self, tool_names: Vec<String>) -> Option<TurnLessons> {
        if !self.enabled() {
            return None;
        }
        let candidates = match self.list().await {
            Ok(stored) => stored
                .into_iter()
                .filter(|item| item.lesson.status == LessonStatus::Active)
                .map(|item| Candidate {
                    id: item.id,
                    lesson: item.lesson,
                    similarity: None,
                })
                .collect(),
            Err(error) => {
                tracing::debug!(%error, "the lessons could not be read for a turn");
                return None;
            }
        };
        let injected = Arc::new(Mutex::new(Vec::new()));
        let hook = LessonsHook {
            candidates,
            tool_names,
            injected: Arc::clone(&injected),
        };
        Some(TurnLessons {
            hook: Arc::new(hook),
            injected,
        })
    }

    /// What follows a finished turn, in the background so the person's result is not held up:
    /// scoring the lessons that were injected and learning from the turn's recoveries. `calls` are
    /// the turn's finished calls in order, `signals` its signals with the end of the turn last.
    pub(crate) fn after_turn(
        self: &Arc<Self>,
        turn: Option<TurnLessons>,
        calls: &[RecoveryInput],
        signals: Vec<TurnSignal>,
    ) {
        if !self.setting_on() {
            return;
        }
        let injected = turn.map(|turn| turn.injected()).unwrap_or_default();
        let recoveries = detect_recoveries(calls);
        if injected.is_empty() && recoveries.is_empty() && signals.is_empty() {
            return;
        }
        let this = Arc::clone(self);
        let handle = tokio::spawn(async move {
            if let Err(error) = this.score_turn(&injected, &signals).await {
                tracing::debug!(%error, "the lessons of a turn could not be scored");
            }
            for recovery in recoveries.iter().take(MAX_REFLECTIONS) {
                this.learn_from_recovery(recovery).await;
            }
        });
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        tasks.retain(|task| !task.is_finished());
        tasks.push(handle);
    }

    /// Waits for the background work of earlier turns.
    #[cfg(test)]
    pub(crate) async fn idle(&self) {
        let tasks: Vec<_> =
            std::mem::take(&mut *self.tasks.lock().unwrap_or_else(PoisonError::into_inner));
        for task in tasks {
            let _ = task.await;
        }
    }

    /// Scores the injected lessons on the turn, feeds the baselines, retires lessons doing worse
    /// than their tool's baseline and enforces the cap.
    pub(crate) async fn score_turn(
        &self,
        injected: &[String],
        signals: &[TurnSignal],
    ) -> Result<(), LessonsError> {
        if signals.is_empty() {
            return Ok(());
        }
        let _io = self.io.lock().await;
        let store = self.open().await?;
        let stored = load(&store).await;
        let scored: Vec<&StoredLesson> = injected
            .iter()
            .filter_map(|id| stored.iter().find(|item| item.id == *id))
            .collect();
        let injected_tools: BTreeSet<Option<&str>> = scored
            .iter()
            .map(|item| item.lesson.tool.as_deref())
            .collect();
        let used_tools: BTreeSet<&str> = signals.iter().filter_map(TurnSignal::tool).collect();
        // A tool's baseline counts only turns that had no lesson of that tool injected.
        let baselines = self.baselines.update(|document| {
            for tool in used_tools {
                if injected_tools.contains(&Some(tool)) {
                    continue;
                }
                if document.tools.contains_key(tool) || document.tools.len() < MAX_BASELINE_TOOLS {
                    document
                        .tools
                        .entry(tool.to_owned())
                        .or_default()
                        .record_turn(Some(tool), signals);
                }
            }
            if !injected_tools.contains(&None) {
                document.general.record_turn(None, signals);
            }
        });
        let policy = RetirementPolicy::default();
        for item in scored {
            let counted = record_outcome(&item.lesson, signals);
            let baseline = baselines.as_ref().and_then(|document| match &counted.tool {
                Some(tool) => document.tools.get(tool),
                None => Some(&document.general),
            });
            let next = retire_if_worse(&counted, baseline, &policy);
            if next != item.lesson {
                let changed = StoredLesson {
                    lesson: next,
                    ..item.clone()
                };
                self.write_existing(&store, &changed).await?;
            }
        }
        self.apply_cap(&store).await;
        Ok(())
    }
}

/// The lessons of one turn: the hook, and which lessons it injected.
pub(crate) struct TurnLessons {
    hook: Arc<LessonsHook>,
    injected: Arc<Mutex<Vec<String>>>,
}

impl TurnLessons {
    /// The hook to install for the turn.
    pub(crate) fn hook(&self) -> Arc<dyn Hook> {
        self.hook.clone()
    }

    /// The ids of the lessons the hook injected.
    fn injected(&self) -> Vec<String> {
        self.injected
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The `OnPrompt` hook that gives the model the lessons that fit the turn, as hints.
#[derive(Debug)]
pub(crate) struct LessonsHook {
    candidates: Vec<Candidate>,
    tool_names: Vec<String>,
    injected: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Hook for LessonsHook {
    fn name(&self) -> &str {
        "lessons"
    }

    async fn on_prompt(&self, prompt: &str) -> Result<OnPrompt, HookError> {
        let injection = select_lessons(
            &self.candidates,
            prompt,
            &self.tool_names,
            &InjectionBudget::default(),
        );
        if injection.ids.is_empty() {
            return Ok(OnPrompt::Continue);
        }
        *self.injected.lock().unwrap_or_else(PoisonError::into_inner) = injection.ids;
        Ok(OnPrompt::Note(injection.note))
    }
}

/// What a finished call is to recovery detection.
pub(crate) fn recovery_input(report: &CallReport) -> RecoveryInput {
    let category = report.outcome.as_str();
    let (outcome, error_text) = match report.outcome {
        CallOutcome::Ok => (RecoveryOutcome::Ok, String::new()),
        CallOutcome::InvalidArguments => (
            RecoveryOutcome::SchemaRejected { category },
            report.result.clone(),
        ),
        CallOutcome::Denied => (RecoveryOutcome::PolicyDenied, report.result.clone()),
        CallOutcome::Failed
        | CallOutcome::UnknownTool
        | CallOutcome::EditNoMatch
        | CallOutcome::EditAmbiguous
        | CallOutcome::RepeatLimit => (
            RecoveryOutcome::ToolError { category },
            report.result.clone(),
        ),
        CallOutcome::Declined | CallOutcome::Skipped | CallOutcome::Interrupted => {
            (RecoveryOutcome::Other, String::new())
        }
        _ => (RecoveryOutcome::Other, String::new()),
    };
    RecoveryInput {
        tool: report.call.name.clone(),
        arguments: report.call.arguments.clone(),
        outcome,
        error_text,
    }
}

/// The lessons of the folder, newest first.
async fn load(store: &NotesStore) -> Vec<StoredLesson> {
    let mut stored = Vec::new();
    for file in store.notes_in(LESSONS_FOLDER).await {
        let Ok(note) = store.read(&file.path).await else {
            continue;
        };
        let Ok(lesson) = Lesson::parse(&note.text) else {
            continue;
        };
        let id = file
            .path
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.'))
            .map_or_else(|| file.path.clone(), |(stem, _)| stem.to_owned());
        stored.push(StoredLesson {
            id,
            path: file.path,
            location: file.location,
            lesson,
        });
    }
    stored.sort_by(|a, b| {
        b.lesson
            .created
            .cmp(&a.lesson.created)
            .then_with(|| a.id.cmp(&b.id))
    });
    stored
}

fn find(stored: &[StoredLesson], id: &str) -> Result<StoredLesson, LessonsError> {
    stored
        .iter()
        .find(|item| item.id == id)
        .cloned()
        .ok_or_else(|| LessonsError::NotFound(id.to_owned()))
}

/// The slug of `lesson`, with `-2`, `-3`, ... added until no lesson has it.
fn unique_slug(taken: &BTreeSet<&str>, lesson: &Lesson) -> String {
    let base = slug(lesson.tool.as_deref(), &lesson.when);
    if !taken.contains(base.as_str()) {
        return base;
    }
    (2..)
        .map(|number| format!("{base}-{number}"))
        .find(|candidate| !taken.contains(candidate.as_str()))
        .unwrap_or(base)
}

/// `old` with its front matter replaced by that of `new_text`: what the person wrote below the
/// front matter stays. A note without front matter is replaced whole.
fn replace_front_matter(old: &str, new_text: &str) -> String {
    match (front_matter_end(old), front_matter_end(new_text)) {
        (Some(old_end), Some(new_end)) => format!("{}{}", &new_text[..new_end], &old[old_end..]),
        _ => new_text.to_owned(),
    }
}

/// The byte offset just after the closing `---` line of the front matter.
fn front_matter_end(text: &str) -> Option<usize> {
    let rest = text.strip_prefix("---\n")?;
    let mut offset = text.len() - rest.len();
    for line in rest.split_inclusive('\n') {
        offset += line.len();
        if line.trim_end() == "---" {
            return Some(offset);
        }
    }
    None
}

/// Removes a temporary file that is no longer needed.
async fn discard(provider: &dyn fm_vfs::FileSystemProvider, temporary: &Location) {
    let _ = provider
        .remove(
            &EntryRef {
                id: EntryId::new(),
                location: temporary.clone(),
            },
            RemoveOptions {
                recursive: false,
                use_trash: false,
            },
            CancellationToken::new(),
        )
        .await;
}

/// The chat role's model as a [`SideModel`] that owns what it needs, so a lesson can be written in
/// the background after the request that caused it is over.
pub(crate) struct OwnedSideModel<G>(pub(crate) G);

#[async_trait]
impl<G: ChatGenerator + Send + Sync> SideModel for OwnedSideModel<G> {
    fn input_bytes(&self) -> usize {
        // The prompts of a lesson are a few hundred characters.
        8 * 1024
    }

    async fn complete(&self, system: &str, prompt: &str) -> Result<String, SideModelError> {
        crate::agent::agent_host::ModelSideCalls::new(&self.0, CancellationToken::new())
            .await
            .complete(system, prompt)
            .await
    }
}

/// The lessons as the settings screen lists them.
pub(crate) async fn list_dto(lessons: &Lessons) -> Result<AgentLessonsDto, LessonsError> {
    let enabled = lessons.setting_on();
    if !lessons.notes_configured() {
        return Ok(AgentLessonsDto {
            enabled,
            notes_configured: false,
            lessons: Vec::new(),
        });
    }
    Ok(AgentLessonsDto {
        enabled,
        notes_configured: true,
        lessons: lessons
            .list()
            .await?
            .iter()
            .map(StoredLesson::to_dto)
            .collect(),
    })
}

#[cfg(test)]
mod tests;
