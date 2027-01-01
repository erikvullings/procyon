//! The headless agent (task 0413): one agent turn in a folder without the desktop app, for
//! scripts, CI and evaluations.
//!
//! It runs the shared [`AgentSession`], the same loop, tools and permissions as the chat and the
//! terminal, with the model named for the run (an endpoint that is never saved, or one saved
//! profile used as it is) and a person who is not there: an approval the policy asks for is
//! answered by `auto_approve`, not left waiting. It returns a [`Trajectory`] of everything the run
//! did, the answer, the tokens and the wall time.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use fm_transport_dto::{ChatFailureDto, FileApprovalDecisionDto};
use fm_vfs::ProviderRegistry;
use sendril_agent::cassette::CassetteError;
use sendril_agent::trajectory::{AgentInfo, Trajectory, TrajectoryEnd, TrajectoryRecorder};
use sendril_agent::{NoteProposal, TokenUsage, TurnEnd, TurnEvent, UsageTally};
pub use sendril_agent::{PermissionMode, Policy};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::agent::agent_host::{
    AgentSession, AgentTooling, ApprovalBroker, ApprovalOwner, ConversationGrants,
    ConversationLedger, ProcessTable, RunScope, SessionSetup, SkillScope,
};
use crate::agent::chat_agent::chat_turn;
use crate::agent::chat_generator::ChatGenerator;
use crate::agent::llm_profiles::{EndpointSettings, LlmProfileError};
use crate::agent::model_cassette::RecordingGenerator;

/// What the model is told about its job and its limits in a headless run.
const HEADLESS_INTRO: &str = "You are an assistant working in a folder on the person's \
     computer, for a task they gave you in one message. Nobody can answer questions while you \
     work, so decide for yourself and finish the task. Paths are relative to the folder and \
     cannot leave it. Use the tools to look at files and, when you are allowed to, to change \
     them; make the call in the same reply rather than saying you will. When the task is done, \
     reply with a short plain-text summary of what you found or did.";

/// What the model is told when it may not change files.
const NO_FILE_CHANGES_INTRO: &str = " You cannot change files.";

/// What the model is told when it may change files.
const FILE_CHANGES_INTRO: &str = " You can create files with write_file (subfolders allowed) and \
     change existing files with edit_file or multi_edit. If a change is declined, stop and say so.";

/// What the model is told when it may not run commands.
const NO_COMMANDS_INTRO: &str = " You cannot run commands.";

/// The model of a headless run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadlessModel {
    /// The model the app's chat role is set to. Nothing is changed.
    ChatRole,
    /// An OpenAI-compatible endpoint named for this run; nothing about it is saved.
    Endpoint(EndpointSettings),
    /// A saved profile (its name or id), used as it is. No role is assigned and no setting
    /// changes.
    SavedProfile(String),
    /// No model: the replies recorded in a cassette file (task 0414). Every request must match a
    /// recorded one, or the run fails with where it differs.
    Replay(PathBuf),
}

/// What a headless run is asked to do.
#[derive(Debug, Clone)]
pub struct HeadlessRequest {
    /// The folder the agent works in.
    pub folder: PathBuf,
    /// The task, as the person would type it.
    pub prompt: String,
    /// The model to ask.
    pub model: HeadlessModel,
    /// What may run without asking, and what is refused.
    pub policy: Policy,
    /// Whether the agent may read public web pages.
    pub allow_web: bool,
    /// Whether the agent may run commands (`exec`), each as the policy allows.
    pub allow_commands: bool,
    /// Answer every approval the policy asks for with yes; otherwise each is declined, so a run
    /// without a person never waits.
    pub auto_approve: bool,
    /// Most model calls; the loop's own limit when `None`.
    pub max_steps: Option<usize>,
    /// Longest the whole run may take; it is stopped when the time is up.
    pub timeout: Option<Duration>,
    /// Write every model call of the run (side calls, sub-agents and compaction included) to this
    /// cassette file, to replay later with [`HeadlessModel::Replay`]. Nothing is written when the
    /// recording holds something that looks like a secret.
    pub record: Option<PathBuf>,
}

/// Why a headless run did not start.
#[derive(Debug, thiserror::Error)]
pub enum HeadlessError {
    /// The folder is missing or not a folder.
    #[error("cannot use the folder {0}")]
    Folder(String),
    /// The prompt is empty.
    #[error("the prompt is empty")]
    EmptyPrompt,
    /// No saved profile has that name or id.
    #[error("no profile named {wanted:?} (have: {known})")]
    UnknownProfile {
        /// What was asked for.
        wanted: String,
        /// The saved profiles' names.
        known: String,
    },
    /// The environment variable that should hold the API key is not set.
    #[error("the environment variable {0} is not set")]
    MissingApiKey(String),
    /// The endpoint settings cannot be used.
    #[error("the endpoint settings are not valid: {0}")]
    Endpoint(LlmProfileError),
    /// The cassette to replay cannot be read.
    #[error("cannot use the cassette: {0}")]
    Cassette(CassetteError),
}

/// What a headless run did.
#[derive(Debug, Clone)]
pub struct HeadlessReport {
    /// Everything the run did, for JSON lines or an ATIF export.
    pub trajectory: Trajectory,
    /// The model's answer, when the run ended with one.
    pub answer: Option<String>,
    /// Why the run did not end with an answer.
    pub failure: Option<String>,
    /// The step lines of the run, the usage line last.
    pub steps: Vec<String>,
    /// Files the run changed, relative to the folder.
    pub changes: Vec<String>,
    /// The tokens of every model call, side calls of tools excluded.
    pub usage: TokenUsage,
    /// How long the run took.
    pub wall: Duration,
    /// Why the recording asked for with `record` was not written, when it was not.
    pub recording_error: Option<String>,
}

impl HeadlessReport {
    /// Whether the run ended with an answer.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.answer.is_some()
    }
}

/// The text of a model failure, for a person at a terminal.
fn failure_text(failure: &ChatFailureDto) -> &'static str {
    match failure {
        ChatFailureDto::InvalidRequest => "the request was invalid",
        ChatFailureDto::NotFound => "the conversation was not found",
        ChatFailureDto::RoleNotAssigned => {
            "no model is assigned to the chat role; name one with --profile or --endpoint, or \
             set it in the app's settings"
        }
        ChatFailureDto::ConsentRequired => {
            "the endpoint is a cloud host that needs consent in the app's settings"
        }
        ChatFailureDto::Unavailable => "the model endpoint failed or is unreachable",
        ChatFailureDto::Empty => "the model returned no text",
        ChatFailureDto::Cancelled => "the request was stopped",
        ChatFailureDto::ImagesNotSupported => "the endpoint does not take images",
        ChatFailureDto::Timeout => "the model did not answer in time",
        ChatFailureDto::ReplyCutOff => "the model stopped at its output limit",
    }
}

/// The key named by `settings`, read from the environment.
pub(crate) fn api_key_of(settings: &EndpointSettings) -> Result<Option<String>, HeadlessError> {
    let Some(name) = &settings.api_key_env else {
        return Ok(None);
    };
    match std::env::var(name) {
        Ok(key) if !key.trim().is_empty() => Ok(Some(key.trim().to_owned())),
        _ => Err(HeadlessError::MissingApiKey(name.clone())),
    }
}

fn folder_location(folder: &Path) -> Result<String, HeadlessError> {
    let invalid = || HeadlessError::Folder(folder.display().to_string());
    let folder = folder.canonicalize().map_err(|_| invalid())?;
    if !folder.is_dir() {
        return Err(invalid());
    }
    url::Url::from_directory_path(&folder)
        .map(String::from)
        .map_err(|()| invalid())
}

/// Runs one turn on `generator`, recording its model calls when the request asks for it.
/// `on_step` sees each step line as it happens.
pub(crate) async fn run_with<G: ChatGenerator>(
    providers: &ProviderRegistry,
    generator: &G,
    request: &HeadlessRequest,
    model_name: &str,
    on_step: &mut (dyn FnMut(&str) + Send),
) -> Result<HeadlessReport, HeadlessError> {
    let Some(path) = &request.record else {
        return run_session(providers, generator, request, model_name, on_step).await;
    };
    let recording = RecordingGenerator::new(generator);
    let mut report = run_session(providers, &recording, request, model_name, on_step).await?;
    report.recording_error = recording.write(path).err().map(|error| error.to_string());
    Ok(report)
}

async fn run_session<G: ChatGenerator>(
    providers: &ProviderRegistry,
    generator: &G,
    request: &HeadlessRequest,
    model_name: &str,
    on_step: &mut (dyn FnMut(&str) + Send),
) -> Result<HeadlessReport, HeadlessError> {
    let folder = folder_location(&request.folder)?;
    if request.prompt.trim().is_empty() {
        return Err(HeadlessError::EmptyPrompt);
    }
    let session_id = Uuid::new_v4();
    let key = session_id.to_string();
    let skills = Arc::new(sendril_agent::SkillIndex::new());
    let broker = ApprovalBroker::default();
    let sources = sendril_agent::SourceRegistry::default();
    let processes = ProcessTable::default();
    let ledger = ConversationLedger::default();
    let grants = ConversationGrants::default();
    let tooling = AgentTooling {
        providers,
        notes: None,
        skills: &skills,
        approvals: &broker,
        sources: &sources,
        processes: &processes,
        ledger: &ledger,
        extensions: None,
        // Headless runs are evaluations and scripts, often against a throwaway endpoint: they
        // keep the device's friction statistics (task 0408) about the person's own sessions.
        friction: None,
        // Nobody answers a headless approval by hand, so there is nothing to learn rules from
        // (task 0409).
        learned: None,
        // A headless run is reproducible: it is given no hints and learns no lessons (task 0410).
        lessons: None,
    };
    let changing = request.policy.mode != sendril_agent::PermissionMode::Plan;
    let mut session = AgentSession::<NoteProposal>::open(
        generator,
        tooling,
        &[],
        SessionSetup {
            folder: &folder,
            question: &request.prompt,
            // Only the folder's own skills, so the same task reads the same on every machine.
            skill_scope: SkillScope::WorkingFolder,
            allow_web: request.allow_web,
            allow_commands: request.allow_commands,
            // Headless runs are reproducible: only the environment turns these on.
            run_code: false,
            web_search_url: "",
            tool_search_threshold: fm_settings::DEFAULT_MCP_TOOL_SEARCH_THRESHOLD,
            allow_file_changes: changing,
            plan_mode: request.policy.mode == sendril_agent::PermissionMode::Plan,
            board_key: &key,
        },
    )
    .await;
    if let Some(steps) = request.max_steps {
        session.limit_steps(steps);
    }
    let intro = format!(
        "{HEADLESS_INTRO}{}{}",
        if changing {
            FILE_CHANGES_INTRO
        } else {
            NO_FILE_CHANGES_INTRO
        },
        if request.allow_commands {
            ""
        } else {
            NO_COMMANDS_INTRO
        }
    );
    let cancellation = CancellationToken::new();
    let mut turn = chat_turn(
        generator,
        session.system_prompt(&intro),
        request.prompt.clone(),
        (session.calling(), session.tool_specs()),
        &cancellation,
    );
    turn.settings_mut().dialect = session.dialect();
    let owner = ApprovalOwner::new(key.clone());
    let grants = grants.of(session_id);
    let scope = RunScope {
        working_directory: None,
        question: &request.prompt,
        allow_file_writes: changing,
        policy: request.policy.clone(),
        named_hosts: Vec::new(),
        owner: &owner,
        process_owner: &key,
        grants: &grants,
        cancellation: cancellation.clone(),
        stopped: None,
    };
    let timed_out = Arc::new(AtomicBool::new(false));
    let timer = request.timeout.map(|limit| {
        let (flag, token) = (Arc::clone(&timed_out), cancellation.clone());
        tokio::spawn(async move {
            tokio::time::sleep(limit).await;
            flag.store(true, Ordering::SeqCst);
            token.cancel();
        })
    });
    let started = Instant::now();
    let mut recorder = TrajectoryRecorder::new(
        key.clone(),
        AgentInfo {
            name: "procyon".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            model_name: Some(model_name.to_owned()),
        },
    );
    recorder.user_message(&request.prompt);
    let mut steps = Vec::new();
    let mut changes = Vec::new();
    let mut tally = UsageTally::default();
    let answer = if request.auto_approve {
        FileApprovalDecisionDto::ThisQuestion
    } else {
        FileApprovalDecisionDto::Decline
    };
    let end = session
        .run(generator, &mut turn, scope, &mut |event| {
            recorder.observe(&event);
            match event {
                TurnEvent::Step(text)
                | TurnEvent::LoopStopped(text)
                | TurnEvent::SourceNote(text)
                | TurnEvent::ProcessEnded { step: text, .. }
                | TurnEvent::Hook(text) => {
                    on_step(&text);
                    steps.push(text);
                }
                TurnEvent::FileChanged(change) => changes.push(change.path),
                // Nobody is here to answer: the policy's question is answered by the request.
                TurnEvent::Approval(approval) => {
                    broker.decide(&approval.id, &owner, answer);
                }
                TurnEvent::Usage(report) => tally.add(&report),
                TurnEvent::Line(_)
                | TurnEvent::Retrying { .. }
                | TurnEvent::Compacted { .. }
                | TurnEvent::Nudge { .. }
                | TurnEvent::Progress(_)
                | TurnEvent::Steered(_)
                | TurnEvent::Call(_) => {}
                _ => {}
            }
        })
        .await;
    if let Some(timer) = timer {
        timer.abort();
    }
    if let Some(line) = tally.line() {
        on_step(&line);
        steps.push(line);
    }
    let timed_out = timed_out.load(Ordering::SeqCst);
    let (end, answer, failure) = match end {
        Ok(TurnEnd::Answer(text)) => (TrajectoryEnd::Answer(text.clone()), Some(text), None),
        Ok(end) => {
            let failure = match &end {
                TurnEnd::Cancelled if timed_out => {
                    format!(
                        "stopped after the {}-second limit",
                        timeout_seconds(request)
                    )
                }
                TurnEnd::Cancelled => "the run was stopped".to_owned(),
                TurnEnd::StepLimit => "stopped at the step limit".to_owned(),
                TurnEnd::LoopStopped(note) => note.clone(),
                TurnEnd::EmptyReply => "the model returned no text".to_owned(),
                TurnEnd::CutOff => "the model's reply was cut off at its output limit".to_owned(),
                TurnEnd::Interrupted { call, .. } => format!(
                    "{} needs a person, which a headless run does not have",
                    call.name
                ),
                TurnEnd::Answer(_) => String::new(),
                _ => "the turn ended in a way this host does not know".to_owned(),
            };
            (TrajectoryEnd::of_turn(&end), None, Some(failure))
        }
        Err(error) => {
            let text = if timed_out {
                format!(
                    "stopped after the {}-second limit",
                    timeout_seconds(request)
                )
            } else {
                failure_text(&error).to_owned()
            };
            (TrajectoryEnd::Failed(text.clone()), None, Some(text))
        }
    };
    // A replay that was sent something it has no recording of fails the run, even when the
    // request was only a tool's side call that the agent worked around.
    let (end, answer, failure) = match generator.failure_detail() {
        Some(detail) => (TrajectoryEnd::Failed(detail.clone()), None, Some(detail)),
        None => (end, answer, failure),
    };
    let trajectory = recorder.finish(end);
    Ok(HeadlessReport {
        usage: trajectory.totals().usage,
        answer,
        failure,
        steps,
        changes,
        wall: started.elapsed(),
        recording_error: None,
        trajectory,
    })
}

fn timeout_seconds(request: &HeadlessRequest) -> u64 {
    request.timeout.map_or(0, |limit| limit.as_secs())
}

/// Maps a profile lookup failure to what the person is told.
pub(crate) fn unknown_profile(
    wanted: &str,
    error: LlmProfileError,
    known: Vec<String>,
) -> HeadlessError {
    match error {
        LlmProfileError::NotFound => HeadlessError::UnknownProfile {
            wanted: wanted.to_owned(),
            known: known.join(", "),
        },
        other => HeadlessError::Endpoint(other),
    }
}

#[cfg(test)]
mod tests;
