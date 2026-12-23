//! Procyon's side of the agent harness (task 0339), shared by the terminal assistant and the chat:
//! file tools over one working folder (local, or remote through its provider, with documents read
//! as text), the skills of a request, and the mapping of harness results to wire DTOs. `sendril-agent`
//! knows nothing of providers, settings or DTOs; this module is where they meet.

mod approvals;
mod approver;
mod changes;
mod command_assessment;
mod compaction;
mod describe;
mod documents;
mod edit;
mod exec;
mod ledger;
mod permissions;
mod remote;
mod rewind;
mod sandbox;
mod session;
mod skill_store;
mod source_gate;
mod stable_prefix;
mod sub_agents;
mod turn_host;
mod turn_report;
mod web;
mod write;

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use fm_transport_dto::{ChatFailureDto, NoteDraftDto, NoteProposalDto};
use fm_vfs::ProviderRegistry;
use sendril_agent::custom::{CustomEntry, CustomKind, discover_custom};
use sendril_agent::instructions::{
    InstructionSource, MAX_INSTRUCTION_BYTES, instruction_candidates, instructions_section,
    read_instructions,
};
use sendril_agent::pdf::{MAX_PDF_BYTES, PdfPage, render_pdf_page};
use sendril_agent::store::StoreHandle;
use sendril_agent::{
    FileTools, Message, NoteProposal, NoteToolCall, NotesAccess, SideModel, SideModelError,
    SkillCatalogue, SkillIndex, SkillLocation, SkillRoots, ToolCalling, ToolOutcome, ToolOutput,
    WholeText, image_media_type, redact_secrets, render_text,
};
use tokio_util::sync::CancellationToken;

pub(crate) use self::approvals::{ApprovalBroker, ApprovalOwner};
pub(crate) use self::approver::Approver;
pub(crate) use self::changes::{
    ChangeScope, ConversationGrants, FolderChanges, GrantAccess, Grants, approval_dto, line_counts,
};
pub(crate) use self::command_assessment::{assessment_dto, site_of_folder, site_of_location};
pub(crate) use self::compaction::{CompactableConversation, CompactionReport, compact_if_needed};
pub(crate) use self::documents::{Documents, SkillFolderDocuments, is_document};
pub(crate) use self::exec::{ProcessRunner, ProcessTable};
pub(crate) use self::ledger::ConversationLedger;
pub(crate) use self::permissions::{mode_from_dto, mode_to_dto, request_policy};
pub(crate) use self::rewind::rewind_changes;
use self::sandbox::continuation;
pub(crate) use self::sandbox::{FileCall, ToolHost};
pub(crate) use self::session::{
    AgentSession, AgentTooling, RunScope, STEP_LIMIT_ANSWER, SessionSetup,
};
use self::skill_store::ProviderStore;
pub(crate) use self::source_gate::{PermissionApprovals, SourceApprovals};
pub(crate) use self::stable_prefix::StablePrefix;
pub(crate) use self::turn_host::{AgentTurnHost, ConversationStore, TurnSettings};
pub(crate) use self::turn_report::{StepLog, TurnOutcome, TurnSink};
pub(crate) use self::web::{NamedHost, WebReader, named_hosts};
mod web_search;
#[cfg(test)]
pub(crate) use self::write::MAX_FILES_PER_QUESTION;
use crate::agent::chat_generator::ChatGenerator;
use crate::agent::file_assistant::truncate_to_bytes;
use crate::agent::llm_profiles::{LlmProfileError, LlmRole};
use sendril_llm::{LlmChatGeneration, ReplyFormat};

/// The local path of a `file:` location, or `None` for any other location.
pub(crate) fn path_from_location(uri: &str) -> Option<PathBuf> {
    url::Url::parse(uri).ok()?.to_file_path().ok()
}

/// The read-only file tools over one working folder.
pub(crate) struct FolderTools {
    host: Option<ToolHost>,
    documents: Documents,
    providers: ProviderRegistry,
    /// Whether the model can look at an image `read_file` returns (task 0472).
    vision: bool,
}

impl FolderTools {
    /// Opens the folder named by `location`; the tools answer with an error when it cannot be used.
    pub(crate) fn open(providers: &ProviderRegistry, location: &str) -> Self {
        Self {
            host: ToolHost::open(providers, location),
            documents: Documents::new(providers),
            providers: providers.clone(),
            vision: false,
        }
    }

    /// Whether `read_file` on an image returns the image itself to the model.
    pub(crate) fn with_vision(mut self, vision: bool) -> Self {
        self.vision = vision;
        self
    }

    /// The bytes of a regular, non-secret file of at most `max` bytes.
    async fn read_bytes(&self, host: &ToolHost, path: &str, max: usize) -> Result<Vec<u8>, String> {
        use tokio::io::AsyncReadExt as _;
        let location = host
            .document_location(&self.providers, path)
            .await
            .map_err(|error| error.to_string())?;
        let unreadable = || format!("{path} cannot be read.");
        let provider = self
            .providers
            .resolve(&location)
            .map_err(|_| unreadable())?;
        let entry = fm_vfs::EntryRef {
            id: fm_domain::EntryId::new(),
            location,
        };
        let reader = provider
            .open_read(&entry, tokio_util::sync::CancellationToken::new())
            .await
            .map_err(|_| unreadable())?;
        let mut bytes = Vec::new();
        reader
            .take(max as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| unreadable())?;
        if bytes.len() > max {
            return Err(format!("{path} is larger than {} KiB.", max / 1024));
        }
        Ok(bytes)
    }

    /// An image file as a result: the image when the model can see it, else a note.
    async fn read_image(&self, host: &ToolHost, path: &str, media_type: &str) -> ToolOutput {
        let step = format!("Read {path}");
        if !self.vision {
            return ToolOutput::new(
                step,
                format!(
                    "{path} is an image ({media_type}). The model in use cannot look at images, \
                     so its content is not available; only its name and type are."
                ),
            );
        }
        match self
            .read_bytes(host, path, sendril_agent::MAX_IMAGE_BYTES)
            .await
        {
            Ok(bytes) => ToolOutput::new(
                step,
                format!(
                    "{path} is an image ({media_type}, {} KiB), attached to this result.",
                    bytes.len().div_ceil(1024)
                ),
            )
            .with_image(media_type, bytes),
            Err(error) => ToolOutput::error(format!("Could not read {path}"), error),
        }
    }

    /// Whether the turn's model is handed images itself.
    fn sees_images(&self) -> bool {
        self.vision
    }

    /// The bytes of the image at `path`, within the limit of a tool result.
    async fn image_bytes(&self, path: &str) -> Result<Vec<u8>, String> {
        let host = self
            .host
            .as_ref()
            .ok_or("file tools are not available for this location.")?;
        self.read_bytes(host, path, sendril_agent::MAX_IMAGE_BYTES)
            .await
    }

    /// Page `page` of the PDF at `path` as a picture.
    async fn page_picture(&self, path: &str, page: u32) -> Result<PdfPage, String> {
        let host = self
            .host
            .as_ref()
            .ok_or("file tools are not available for this location.")?;
        let data = self.read_bytes(host, path, MAX_PDF_BYTES).await?;
        tokio::task::spawn_blocking(move || render_pdf_page(data, page))
            .await
            .map_err(|error| format!("{path}: {error}"))?
            .map_err(|error| format!("{path}: {error}."))
    }

    /// The folder, when it could be opened.
    pub(crate) fn host(&self) -> Option<&ToolHost> {
        self.host.as_ref()
    }

    /// The document reader of the folder.
    pub(crate) fn documents(&self) -> &Documents {
        &self.documents
    }

    async fn run(&self, call: FileCall) -> ToolOutput {
        match &self.host {
            Some(host) => match self.documents.run(host, &call).await {
                Some(output) => output,
                None => host.run(call).await,
            },
            None => ToolOutput::error(
                "Looked up a file",
                "file tools are not available for this location.",
            ),
        }
    }
}

#[async_trait]
impl FileTools for FolderTools {
    async fn list_dir(&self, path: &str) -> ToolOutput {
        self.run(FileCall::ListDir {
            path: path.to_owned(),
        })
        .await
    }

    async fn read_file(&self, path: &str, offset: usize) -> ToolOutput {
        if offset == 0
            && let (Some(host), Some(media_type)) = (&self.host, image_media_type(path))
        {
            return self.read_image(host, path, media_type).await;
        }
        self.run(FileCall::ReadFile {
            path: path.to_owned(),
            offset: Some(offset),
        })
        .await
    }

    async fn read_page(&self, path: &str, page: u32) -> ToolOutput {
        let step = format!("Read page {page} of {path}");
        if !self.vision {
            return ToolOutput::error(
                step,
                "the model in use cannot look at images, so a page cannot be shown to it. Read \
                 the file without `page` for its text.",
            );
        }
        match self.page_picture(path, page).await {
            Ok(shown) => ToolOutput::new(
                step,
                format!(
                    "Page {page} of {} of {path}, attached to this result as a picture.",
                    shown.pages
                ),
            )
            .with_image("image/png", shown.png),
            Err(error) => ToolOutput::error(step, error),
        }
    }

    async fn grep(&self, pattern: &str, path: Option<&str>) -> ToolOutput {
        self.run(FileCall::Grep {
            pattern: pattern.to_owned(),
            path: path.map(str::to_owned),
        })
        .await
    }

    async fn glob(&self, pattern: &str, path: Option<&str>) -> ToolOutput {
        self.run(FileCall::Glob {
            pattern: pattern.to_owned(),
            path: path.map(str::to_owned),
        })
        .await
    }

    async fn footprint_path(&self, path: &str) -> Result<String, String> {
        match &self.host {
            Some(host) => host.footprint_path(path),
            None => sendril_agent::normalize_footprint_path(path),
        }
    }

    async fn read_whole(&self, path: &str, max: usize) -> Result<WholeText, String> {
        // `read_file` page by page, each continued at the offset its cut-off note names.
        let mut text = String::new();
        let mut offset = 0;
        loop {
            let page = self.read_file(path, offset).await.text;
            if let Some(message) = page.strip_prefix("Error: ") {
                return Err(message.to_owned());
            }
            let (body, next) = continuation(&page);
            text.push_str(body);
            match next {
                Some(next) if next > offset && text.len() < max => offset = next,
                Some(_) => {
                    return Ok(WholeText {
                        text,
                        truncated: true,
                    });
                }
                None => {
                    return Ok(WholeText {
                        text,
                        truncated: false,
                    });
                }
            }
        }
    }
}

/// Tokens of the window left free for the reply when the input of a call outside the conversation
/// is sized. No cap is sent: the room covers a short summary and a model that reasons first.
const SIDE_REPLY_ROOM_TOKENS: u32 = 8192;
/// Text one side call takes when the model's window is not known.
const DEFAULT_SIDE_INPUT_BYTES: usize = 24 * 1024;
/// Most text one side call takes, however large the window.
const MAX_SIDE_INPUT_BYTES: usize = 96 * 1024;

/// Model calls outside the conversation (`summarize_file`): the chat role's model with a fresh
/// context, no history and no tools.
pub(crate) struct ModelSideCalls<'a, G> {
    generator: &'a G,
    input_bytes: usize,
    cancellation: CancellationToken,
    /// Whether the person stopped the turn, for hosts that track it outside the token.
    stopped: Option<Box<dyn Fn() -> bool + Send + Sync + 'a>>,
}

impl<'a, G: ChatGenerator> ModelSideCalls<'a, G> {
    /// Side calls sized to the chat model's window, stopped by `cancellation`.
    pub(crate) async fn new(generator: &'a G, cancellation: CancellationToken) -> Self {
        let window = generator.context_window(LlmRole::Chat).await;
        Self {
            generator,
            input_bytes: side_input_bytes(window),
            cancellation,
            stopped: None,
        }
    }

    /// Also stops before a call once `stopped` says the person stopped the turn.
    pub(crate) fn stopped_when(mut self, stopped: impl Fn() -> bool + Send + Sync + 'a) -> Self {
        self.stopped = Some(Box::new(stopped));
        self
    }
}

/// The text one side call takes for a window of `tokens`: about two bytes a token (text runs
/// three to four), less room for the instructions and the summary.
fn side_input_bytes(tokens: Option<u32>) -> usize {
    tokens.map_or(DEFAULT_SIDE_INPUT_BYTES, |tokens| {
        (tokens as usize)
            .saturating_sub(SIDE_REPLY_ROOM_TOKENS as usize + 1024)
            .saturating_mul(2)
            .clamp(8 * 1024, MAX_SIDE_INPUT_BYTES)
    })
}

#[async_trait]
impl<G: ChatGenerator> SideModel for ModelSideCalls<'_, G> {
    fn input_bytes(&self) -> usize {
        self.input_bytes
    }

    async fn complete(&self, system: &str, prompt: &str) -> Result<String, SideModelError> {
        if self.cancellation.is_cancelled()
            || self.stopped.as_ref().is_some_and(|stopped| stopped())
        {
            return Err(SideModelError("the person stopped the request".to_owned()));
        }
        let reply = self
            .generator
            .generate_for_role(
                LlmRole::Chat,
                LlmChatGeneration {
                    followups: Vec::new(),
                    tools: Vec::new(),
                    system_prompt: system.to_owned(),
                    user_prompt: prompt.to_owned(),
                    images: Vec::new(),
                    maximum_tokens: None,
                    context_window: None,
                    temperature: None,
                    reply: ReplyFormat::Text,
                    thinking: sendril_llm::ThinkingRequest::Background,
                },
                &self.cancellation,
                &mut |_| {},
            )
            .await
            .map_err(|error| {
                tracing::warn!(error = %error, "a model call outside the conversation failed");
                SideModelError(error.to_string())
            })?;
        if reply.trim().is_empty() {
            return Err(SideModelError("the model returned no text".to_owned()));
        }
        Ok(reply)
    }
}

/// What `read_file` is described as here: the folder tools convert documents to text.
pub(crate) const READ_FILE_DESCRIPTION: &str = "Reads a text file, or the text of an EPUB, Word, \
     PDF, PowerPoint or Excel document or a web page (HTML, without its markup). A long file is \
     cut off with a note: continue with the offset it names.";

/// Which skill folders a request may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkillScope {
    /// The person's own folders and the project's, up to its git root (a desktop host).
    HostWide,
    /// Only the working folder's own `.claude/skills` and `.agents/skills` (a browser client of a
    /// server, which must not see the host's home or the folders above the working folder).
    WorkingFolder,
}

/// What an agent knows about the project of one request: its skills and its instructions.
pub(crate) struct ProjectContext {
    /// Skill folders, then the notes that match the question.
    pub(crate) skills: SkillCatalogue,
    /// The prompt section with the `AGENTS.md`/`CLAUDE.md` instructions; empty without any.
    pub(crate) instructions: String,
    /// The custom commands and agents of the project and the person (task 0400).
    pub(crate) custom: Vec<CustomEntry>,
}

/// Most notes searched for a skill invoked with `/name`, and offered for completion.
pub(crate) const MAX_NOTE_SKILLS: usize = 200;
/// Longest skill text sent with an invoked skill, in bytes.
const MAX_SKILL_TEXT: usize = 16 * 1024;

/// The folder whose skills a chat can use: the folder it follows; without one, on a desktop host,
/// the person's home folder, which gives their own skills alone. `None` when neither applies.
pub(crate) fn skills_directory(
    working_directory: Option<&str>,
    scope: SkillScope,
) -> Option<String> {
    match (working_directory, scope) {
        (Some(folder), _) => Some(folder.to_owned()),
        (None, SkillScope::HostWide) if !cfg!(test) => {
            dirs::home_dir().map(|home| home.to_string_lossy().into_owned())
        }
        (None, _) => None,
    }
}

/// The skills a chat can invoke with `/name`: the followed folder's, the person's own (on a desktop
/// host) and the notes (task 0377).
pub(crate) async fn list_skills(
    index: &SkillIndex,
    providers: &ProviderRegistry,
    notes: Option<&dyn NotesAccess>,
    working_directory: Option<&str>,
    scope: SkillScope,
) -> Vec<fm_transport_dto::ChatSkillDto> {
    let (mut catalogue, custom) = match skills_directory(working_directory, scope) {
        Some(directory) => {
            let context = project_context(index, providers, notes, &directory, "", scope).await;
            (context.skills, context.custom)
        }
        None => (SkillCatalogue::default(), Vec::new()),
    };
    if let Some(notes) = notes {
        catalogue.add_notes(notes.list_skills(MAX_NOTE_SKILLS).await);
    }
    let mut listed: Vec<fm_transport_dto::ChatSkillDto> = catalogue
        .skills()
        .iter()
        .map(|skill| fm_transport_dto::ChatSkillDto {
            name: skill.name.clone(),
            description: skill.description.clone(),
            source: skill.source.label().to_owned(),
        })
        .collect();
    listed.extend(custom_listing(&custom, &catalogue));
    listed
}

/// Commands and agents as completion entries: they complete like skills, and a skill of the same
/// name keeps the name (task 0400).
pub(crate) fn custom_listing(
    custom: &[CustomEntry],
    catalogue: &SkillCatalogue,
) -> Vec<fm_transport_dto::ChatSkillDto> {
    custom
        .iter()
        .filter(|entry| catalogue.find(&entry.name).is_none())
        .map(|entry| {
            let hint = entry
                .argument_hint
                .as_deref()
                .map_or_else(String::new, |hint| format!(" {hint}"));
            fm_transport_dto::ChatSkillDto {
                name: entry.name.clone(),
                description: format!("({}{hint}) {}", entry.kind.label(), entry.description),
                source: entry.source.label().to_owned(),
            }
        })
        .collect()
}

/// The instructions of the skill invoked with `/name`, worded for the question; `None` when there is
/// no such skill. Folder skills come first, then the person's own, then notes. Terminal and chat
/// both use it (tasks 0343, 0377).
pub(crate) async fn invoked_skill_text(
    index: &SkillIndex,
    providers: &ProviderRegistry,
    notes: Option<&dyn NotesAccess>,
    working_directory: Option<&str>,
    invocation: Invocation<'_>,
    scope: SkillScope,
) -> Option<Invoked> {
    let name = invocation.name.trim().trim_start_matches('/');
    let (mut catalogue, custom) = match skills_directory(working_directory, scope) {
        Some(directory) => {
            let context = project_context(index, providers, notes, &directory, name, scope).await;
            (context.skills, context.custom)
        }
        None => (SkillCatalogue::default(), Vec::new()),
    };
    if catalogue.find(name).is_none()
        && let Some(entry) = custom
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
    {
        return Some(custom_invoked(entry, &invocation));
    }
    if catalogue.find(name).is_none()
        && let Some(notes) = notes
    {
        catalogue.add_notes(notes.list_skills(MAX_NOTE_SKILLS).await);
    }
    let skill = catalogue.find(name)?;
    let text = match &skill.location {
        SkillLocation::Folder { .. } => skill.read_body().await?.ok()?,
        SkillLocation::Note(path) => {
            let notes = notes?;
            match notes.run(NoteToolCall::Read { path: path.clone() }).await {
                ToolOutcome::Output(output) => output.text,
                ToolOutcome::Interrupt(_) => return None,
            }
        }
    };
    Some(Invoked {
        text: format!(
            "The person invoked the skill `{}` for this question; follow its instructions:\n{}",
            skill.name,
            redact_secrets(truncate_to_bytes(&text, MAX_SKILL_TEXT))
        ),
        only_tools: None,
    })
}

/// What the person typed after `/`: the name and what followed it.
pub(crate) struct Invocation<'a> {
    /// The name after `/`.
    pub(crate) name: &'a str,
    /// The rest of the person's message, for a command's `$ARGUMENTS`.
    pub(crate) arguments: &'a str,
}

/// What an invoked skill, command or agent adds to the question.
pub(crate) struct Invoked {
    /// The text added to the question's context.
    pub(crate) text: String,
    /// For an agent that lists its tools, the only ones this turn may call (task 0400).
    pub(crate) only_tools: Option<Vec<String>>,
}

/// The text a custom command or agent adds to the question (task 0400).
fn custom_invoked(entry: &CustomEntry, invocation: &Invocation<'_>) -> Invoked {
    let body = redact_secrets(truncate_to_bytes(&entry.body, MAX_SKILL_TEXT));
    match entry.kind {
        CustomKind::Command => Invoked {
            text: format!(
                "The person ran the command `/{}`; carry it out:\n{}",
                entry.name,
                redact_secrets(truncate_to_bytes(
                    &entry.expand(invocation.arguments),
                    MAX_SKILL_TEXT
                ))
            ),
            only_tools: None,
        },
        CustomKind::Agent => {
            let limit = if entry.tools.is_empty() {
                String::new()
            } else {
                format!(" You may call only: {}.", entry.tools.join(", "))
            };
            Invoked {
                text: format!(
                    "The person invoked the agent `{}` for this question; act as that agent.{limit}\n{body}",
                    entry.name
                ),
                only_tools: (!entry.tools.is_empty()).then(|| entry.tools.clone()),
            }
        }
    }
}

/// The skills and instructions for one request (task 0342). A local working folder: the
/// project's skill folders and instruction files up to its git root, and on a desktop host the
/// person's own. A folder on another machine: only its own skill folders and instruction files,
/// read through its provider (never the remote home or the folders above), plus the person's own
/// local ones on a desktop host. A browser client of a server sees only the working folder's own.
/// `index` remembers the skill headers between requests.
pub(crate) async fn project_context(
    index: &SkillIndex,
    providers: &ProviderRegistry,
    notes: Option<&dyn NotesAccess>,
    working_directory: &str,
    question: &str,
    scope: SkillScope,
) -> ProjectContext {
    // Tests never read the real home folder.
    let home = if cfg!(test) || scope == SkillScope::WorkingFolder {
        None
    } else {
        dirs::home_dir()
    };
    let local = StoreHandle::local();
    let mut custom: Vec<CustomEntry> = Vec::new();
    let (mut skills, project_instructions) = match path_from_location(working_directory) {
        Some(directory) => {
            let roots = match scope {
                SkillScope::HostWide => SkillRoots {
                    // The person's own folders are added below, for every kind of folder.
                    user: Vec::new(),
                    ..SkillRoots::standard(Some(&directory), home.as_deref(), &[])
                },
                SkillScope::WorkingFolder => {
                    SkillRoots::working_folder(&directory.to_string_lossy())
                }
            };
            let folders = match scope {
                SkillScope::HostWide => project_folders(&directory, home.as_deref()),
                SkillScope::WorkingFolder => vec![directory.clone()],
            };
            let skills = index.discover(&local, &roots).await;
            custom = discover_custom(&local, &roots).await;
            (
                skills,
                local_instruction_candidates(&local, &directory, &folders),
            )
        }
        None => match ProviderStore::open(providers, working_directory) {
            Some(remote) => {
                let remote = StoreHandle::new(remote);
                let skills = index
                    .discover(&remote, &SkillRoots::working_folder(""))
                    .await;
                custom = discover_custom(&remote, &SkillRoots::working_folder("")).await;
                let candidates = instruction_candidates(&remote, &[String::new()], |_, name| {
                    (name.to_owned(), Some(name.to_owned()))
                });
                (skills, candidates)
            }
            None => (SkillCatalogue::default(), Vec::new()),
        },
    };
    if let Some(home) = &home {
        let mut user_roots = SkillRoots::standard(None, Some(home), &[]);
        user_roots.project.clear();
        skills.merge(index.discover(&local, &user_roots).await);
        for entry in discover_custom(&local, &user_roots).await {
            if !custom.iter().any(|known| {
                known.kind == entry.kind && known.name.eq_ignore_ascii_case(&entry.name)
            }) {
                custom.push(entry);
            }
        }
    }
    if let Some(notes) = notes {
        skills.add_notes(notes.skills(question).await);
    }
    let mut candidates = home
        .as_deref()
        .map(|home| home_instruction_candidates(&local, home))
        .unwrap_or_default();
    candidates.extend(project_instructions);
    let instructions =
        instructions_section(&read_instructions(&candidates, MAX_INSTRUCTION_BYTES).await);
    ProjectContext {
        skills,
        instructions,
        custom,
    }
}

/// The folders of the project, outermost first: the working folder and its parents up to the
/// nearest git root, never the home folder or above it.
fn project_folders(directory: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut folders = Vec::new();
    for folder in directory.ancestors() {
        if Some(folder) == home {
            break;
        }
        folders.push(folder.to_path_buf());
        if folder.join(".git").exists() {
            break;
        }
    }
    if !folders
        .last()
        .is_some_and(|folder| folder.join(".git").exists())
    {
        // No git root: only the working folder itself.
        folders.truncate(1);
    }
    folders.reverse();
    folders
}

/// Instruction files in the project's folders, named relative to the working folder; only the
/// working folder's own can be read further with `read_file`.
fn local_instruction_candidates(
    local: &StoreHandle,
    directory: &Path,
    folders: &[PathBuf],
) -> Vec<InstructionSource> {
    let texts: Vec<String> = folders
        .iter()
        .map(|folder| folder.to_string_lossy().into_owned())
        .collect();
    let working = directory.to_string_lossy().into_owned();
    instruction_candidates(local, &texts, |folder, name| {
        if folder == working {
            return (name.to_owned(), Some(name.to_owned()));
        }
        let depth = Path::new(&working)
            .strip_prefix(folder)
            .map_or(0, |rest| rest.components().count());
        (format!("{}{name}", "../".repeat(depth)), None)
    })
}

/// The person's own instruction files.
fn home_instruction_candidates(local: &StoreHandle, home: &Path) -> Vec<InstructionSource> {
    [".claude/CLAUDE.md", ".agents/AGENTS.md"]
        .into_iter()
        .map(|name| InstructionSource {
            store: local.clone(),
            path: home.join(name).to_string_lossy().into_owned(),
            label: format!("~/{name}"),
            readable_as: None,
        })
        .collect()
}

/// How the chat role's model calls tools: natively once a probe found it can, else the text
/// protocol. The profile is the neutral one: no measurement has shown a model-specific one to
/// help (task 0388).
pub(crate) async fn tool_calling(
    generator: &impl ChatGenerator,
) -> (ToolCalling, sendril_agent::ModelProfile) {
    let profile = sendril_agent::ModelProfile::default();
    (
        profile.calling(generator.native_tool_calling(LlmRole::Chat).await),
        profile,
    )
}

/// A conversation as a generation request takes it: for the text protocol, all of it rendered as
/// the prompt; natively, the leading user message as the prompt and the rest as structured
/// follow-up messages (task 0341).
pub(crate) fn generation_parts(
    mut messages: Vec<Message>,
    calling: ToolCalling,
) -> (String, Vec<Message>) {
    match calling {
        ToolCalling::Text => (render_text(&messages), Vec::new()),
        ToolCalling::Native => {
            let prompt = match messages.first_mut() {
                Some(Message::User(prompt)) => std::mem::take(prompt),
                _ => return (String::new(), messages),
            };
            messages.remove(0);
            (prompt, messages)
        }
    }
}

/// Why a model call failed, as the agents report it.
pub(crate) fn chat_failure(error: LlmProfileError) -> ChatFailureDto {
    if !matches!(error, LlmProfileError::Cancelled) {
        // The person sees one short message; the log keeps the cause.
        tracing::warn!(error = %error, "the assistant's model call failed");
    }
    match error {
        LlmProfileError::ConsentRequired(_) => ChatFailureDto::ConsentRequired,
        LlmProfileError::RoleNotAssigned => ChatFailureDto::RoleNotAssigned,
        LlmProfileError::Cancelled => ChatFailureDto::Cancelled,
        LlmProfileError::Timeout => ChatFailureDto::Timeout,
        LlmProfileError::ReplyCutOff => ChatFailureDto::ReplyCutOff,
        _ => ChatFailureDto::Unavailable,
    }
}

/// A harness note proposal as the wire carries it.
pub(crate) fn note_proposal_dto(proposal: NoteProposal) -> NoteProposalDto {
    NoteProposalDto {
        path: proposal.path,
        draft: NoteDraftDto {
            title: proposal.title,
            file_name: proposal.file_name,
            tags: proposal.tags,
            content: proposal.content,
            redactions: proposal.redactions,
        },
    }
}

/// A drafted note as the harness carries a proposal.
pub(crate) fn note_proposal(path: Option<String>, draft: NoteDraftDto) -> NoteProposal {
    NoteProposal {
        path,
        title: draft.title,
        file_name: draft.file_name,
        tags: draft.tags,
        content: draft.content,
        redactions: draft.redactions,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fm_vfs_local::LocalFileSystemProvider;

    use super::*;
    use crate::agent::agent_host::sandbox::MAX_READ_BYTES;

    fn folder(dir: &Path) -> FolderTools {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        let url = url::Url::from_directory_path(dir.canonicalize().unwrap()).unwrap();
        FolderTools::open(&providers, url.as_str())
    }

    #[tokio::test]
    async fn a_whole_file_is_read_page_by_page_without_the_cut_off_notes() {
        let dir = tempfile::tempdir().unwrap();
        let text = "line of text\n".repeat(MAX_READ_BYTES / 4);
        std::fs::write(dir.path().join("long.txt"), &text).unwrap();
        let tools = folder(dir.path());

        let whole = tools.read_whole("long.txt", 1024 * 1024).await.unwrap();
        assert_eq!(whole.text, text);
        assert!(!whole.truncated);

        let start = tools.read_whole("long.txt", 10).await.unwrap();
        assert_eq!(start.text.len(), MAX_READ_BYTES);
        assert!(start.truncated);

        assert_eq!(
            tools.read_whole("missing.txt", 100).await,
            Err("missing.txt is not available.".to_owned())
        );
    }

    #[tokio::test]
    async fn an_image_is_returned_as_an_image_part_for_a_model_that_sees() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("shot.PNG"), [137, 80, 78, 71]).unwrap();
        std::fs::write(dir.path().join(".env.png"), [1]).unwrap();
        let seeing = folder(dir.path()).with_vision(true);
        let output = seeing.read_file("shot.PNG", 0).await;
        assert_eq!(output.images.len(), 1, "{}", output.text);
        assert_eq!(output.images[0].media_type, "image/png");
        assert_eq!(output.images[0].data, [137, 80, 78, 71]);
        assert!(output.text.contains("attached"), "{}", output.text);
        // A secret-looking name is refused, and a blind model gets a note and no image.
        let secret = seeing.read_file(".env.png", 0).await;
        assert!(
            secret.images.is_empty() && secret.text.starts_with("Error"),
            "{}",
            secret.text
        );
        let blind = folder(dir.path()).read_file("shot.PNG", 0).await;
        assert!(blind.images.is_empty());
        assert!(
            blind.text.contains("cannot look at images"),
            "{}",
            blind.text
        );
    }

    #[test]
    fn a_side_call_takes_about_two_bytes_a_token_within_bounds() {
        assert_eq!(side_input_bytes(None), DEFAULT_SIDE_INPUT_BYTES);
        assert_eq!(side_input_bytes(Some(2048)), 8 * 1024);
        assert_eq!(
            side_input_bytes(Some(32 * 1024)),
            (32 * 1024 - 8192 - 1024) * 2
        );
        assert_eq!(side_input_bytes(Some(1_000_000)), MAX_SIDE_INPUT_BYTES);
    }

    // --- custom commands and agents (task 0400) ---

    async fn invoke(dir: &Path, name: &str, arguments: &str) -> Option<Invoked> {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        let url = url::Url::from_directory_path(dir.canonicalize().unwrap()).unwrap();
        invoked_skill_text(
            &SkillIndex::new(),
            &providers,
            None,
            Some(url.as_str()),
            Invocation { name, arguments },
            SkillScope::WorkingFolder,
        )
        .await
    }

    fn project_with_custom_files() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join(".claude");
        std::fs::create_dir_all(claude.join("commands")).unwrap();
        std::fs::create_dir_all(claude.join("agents")).unwrap();
        std::fs::create_dir_all(claude.join("skills/deploy")).unwrap();
        std::fs::write(
            claude.join("commands/fix.md"),
            "---\ndescription: Fix an issue\nargument-hint: [number]\n---\nFix issue $1 and add a test.\n",
        )
        .unwrap();
        std::fs::write(
            claude.join("agents/reviewer.md"),
            "---\ndescription: Reviews code\ntools: read_file, grep\n---\nYou review code and never edit it.\n",
        )
        .unwrap();
        // A skill and a command with one name: the skill keeps it.
        std::fs::write(claude.join("commands/deploy.md"), "Deploy the command way").unwrap();
        std::fs::write(
            claude.join("skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: Deploy it\n---\nDeploy the skill way.",
        )
        .unwrap();
        dir
    }

    #[tokio::test]
    async fn commands_and_agents_complete_after_slash_and_a_skill_keeps_its_name() {
        let dir = project_with_custom_files();
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        let url = url::Url::from_directory_path(dir.path().canonicalize().unwrap()).unwrap();
        let listed = list_skills(
            &SkillIndex::new(),
            &providers,
            None,
            Some(url.as_str()),
            SkillScope::WorkingFolder,
        )
        .await;
        let find = |name: &str| listed.iter().find(|skill| skill.name == name).unwrap();
        assert_eq!(find("fix").description, "(command [number]) Fix an issue");
        assert_eq!(find("reviewer").description, "(agent) Reviews code");
        assert_eq!(
            find("deploy").description,
            "Deploy it",
            "the skill, not the command"
        );
        assert_eq!(listed.len(), 3);
    }

    #[tokio::test]
    async fn a_command_runs_with_its_arguments_and_an_agent_limits_the_tools() {
        let dir = project_with_custom_files();
        let command = invoke(dir.path(), "/fix", "42").await.unwrap();
        assert!(
            command.text.contains("`/fix`")
                && command.text.contains("Fix issue 42 and add a test.")
        );
        assert_eq!(command.only_tools, None);

        let agent = invoke(dir.path(), "reviewer", "check src").await.unwrap();
        assert!(agent.text.contains("You review code and never edit it."));
        assert!(agent.text.contains("only: read_file, grep"));
        assert_eq!(
            agent.only_tools,
            Some(vec!["read_file".to_owned(), "grep".to_owned()])
        );

        let skill = invoke(dir.path(), "deploy", "").await.unwrap();
        assert!(skill.text.contains("Deploy the skill way."));
        assert!(invoke(dir.path(), "missing", "").await.is_none());
    }
}
