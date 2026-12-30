//! Terminal assistance (tasks 0333 and 0336): answers about the embedded terminal through the chat
//! role (0322). `command`, `explain` and `fix` are one-shot. `ask` runs in a per-tab session with
//! the person's chosen context and may use read-only tools; a command it wants to run is only
//! proposed, and runs after the person approves it. Nothing is saved to disk.

mod agent_tools;
mod command_details;
mod commands;
mod context;
mod records;
mod saved;
mod session;

use std::sync::Arc;

use async_trait::async_trait;

use sendril_agent::{
    FileChange, Message, Reasoning, SkillIndex, ToolCallRecord, ToolCalling, ToolSpec,
};

pub(crate) use saved::STORE_DIRECTORY as SAVED_SESSIONS_DIRECTORY;
pub(crate) use sendril_agent::{NotesAccess, redact_secrets};
pub(crate) use session::Sessions;

use fm_transport_dto::{
    ChatFailureDto, TerminalAssistEventDto, TerminalAssistFilesDto, TerminalAssistKindDto,
    TerminalAssistReplyDto, TerminalAssistRequestDto, TerminalAssistSkillDto,
    TerminalSavedSessionDto, TerminalToolResultDto,
};
use fm_vfs::ProviderRegistry;
use tokio_util::sync::CancellationToken;

use sendril_agent::text::newest_bytes;

use crate::agent::agent_host::{
    AgentSession, AgentTooling, AgentTurnHost, ApprovalBroker, ApprovalOwner,
    CompactableConversation, CompactionReport, ConversationLedger, ConversationStore, Documents,
    GrantAccess, Grants, ModelSideCalls, ProcessTable, RunScope, SessionSetup, SkillScope,
    StablePrefix, StepLog, ToolHost, TurnOutcome, TurnSettings, TurnSink, approval_dto,
    chat_failure, compact_if_needed, is_document, note_proposal_dto, request_policy,
};
use crate::agent::chat_generator::ChatGenerator;
use crate::agent::llm_profiles::LlmRole;
use sendril_llm::{LlmChatGeneration, ReplyFormat, ThinkingRequest};

use self::agent_tools::TerminalInterrupt;
use self::context::{AttachedFile, render_activity, render_context, state_sections};

/// Longest natural-language request, in characters.
const MAX_REQUEST_CHARS: usize = 2 * 1024;
/// Most transcript bytes sent; the newest output is kept.
const MAX_TRANSCRIPT_BYTES: usize = 16 * 1024;
/// Most files attached with `@path` to one question.
const MAX_ATTACHED_FILES: usize = 5;
/// Longest session id, in characters.
const MAX_SESSION_ID_CHARS: usize = 64;
/// Most output bytes of an approved command shown to the model.
const MAX_COMMAND_OUTPUT_BYTES: usize = 8 * 1024;

const ASK_INTRO: &str = "You are the assistant in the person's embedded terminal. The context \
     shows their system, folder, selection and recent commands. Answer briefly and use only what \
     you can see or look up. A `Folder listing` in the context already names every file there: \
     use it, and never list the folder again. Look files up and read them with your tools; \
     never suggest a command (such as `ls` or `cat`) for something a tool can do. To suggest a \
     command for the person to review, write it on its own final line as `Command: <command>`. \
     Prefer read-only commands and never chain several destructive steps.";
/// How the model calls tools when the endpoint has no native tool calling.
const ASK_TEXT_TOOLS: &str = "\nYou may use tools. To use one, reply with exactly one line and \
     nothing else: `TOOL {json}`. Then wait for the result. Paths are relative to the working \
     folder and cannot leave it. Look things up instead of guessing. Never say you will look \
     something up without making the TOOL call in the same reply. Finish the whole task before \
     you answer: keep calling tools until every file you need is read and any file you were asked \
     to create is written. Never stop to report progress or to ask whether to continue; a reply \
     without a TOOL line ends the task.";
/// The same, when the endpoint takes the tools natively.
const ASK_NATIVE_TOOLS: &str = "\nYou may use the tools you are given, and call up to 8 in one reply (for example to read \
     several files at once). Paths \
     are relative to the working folder and cannot leave it. Look things up instead of guessing. \
     Never say you will look something up without calling the tool in the same reply. Finish \
     the whole task before you answer: keep calling tools until every file you need is read and \
     any file you were asked to create is written. Never stop to report progress or to ask \
     whether to continue; a reply without a tool call ends the task.";

/// The terminal's intro for an `ask`: its role, and how tools are called.
fn ask_intro(calling: ToolCalling) -> String {
    format!(
        "{ASK_INTRO}{}",
        match calling {
            ToolCalling::Native => ASK_NATIVE_TOOLS,
            ToolCalling::Text => ASK_TEXT_TOOLS,
        }
    )
}

const COMMAND_PROMPT: &str = "You turn a request into one command for the person's shell. Reply \
     with exactly one line containing only the command: no explanation, no markdown, no code \
     fences. Prefer read-only commands when they satisfy the request, and never chain several \
     destructive steps.";
const EXPLAIN_PROMPT: &str = "You explain recent terminal output for the person. Say what happened \
     in a few short sentences, and whether it is an error. Use only what the output shows, and say \
     when it does not tell you enough.";
const FIX_PROMPT: &str = "The recent terminal output ends with a failed command. Explain the most \
     likely cause in one or two sentences. Then, on its own final line, write `Command: ` followed \
     by one corrected shell command. If no safe command is clear, leave out that line.";

/// Answers one terminal assistance request through the chat role.
pub(crate) async fn reply(
    generator: &impl ChatGenerator,
    host: &TerminalHost<'_>,
    request: TerminalAssistRequestDto,
) -> Result<TerminalAssistReplyDto, ChatFailureDto> {
    reply_streaming(generator, host, request, &mut |_| {}).await
}

/// What the terminal assistant needs from the application.
pub(crate) struct TerminalHost<'a> {
    /// The providers its working folder is opened through.
    pub(crate) providers: &'a ProviderRegistry,
    /// The per-tab sessions.
    pub(crate) sessions: &'a Sessions,
    /// The file changes waiting for the person's answer (task 0371).
    pub(crate) approvals: &'a ApprovalBroker,
    /// The tools of the running MCP servers (task 0370).
    pub(crate) sources: &'a sendril_agent::SourceRegistry,
    /// Source tools above which they are searched instead of listed (task 0470).
    pub(crate) tool_search_threshold: u32,
    /// The notes folder, when set up.
    pub(crate) notes: Option<&'a dyn NotesAccess>,
    /// The skill headers remembered between requests.
    pub(crate) skills: &'a Arc<SkillIndex>,
    /// Where session records go, when the person turned that on and a notes folder is set (0358).
    pub(crate) records: Option<&'a crate::agent::notes::SessionRecords>,
    /// The person's permission rules and default mode (task 0391).
    pub(crate) permissions: fm_settings::AgentPermissionSettings,
    /// The background processes the assistants started (task 0392).
    pub(crate) processes: &'a ProcessTable,
    /// What each conversation and session remembers between requests (task 0401).
    pub(crate) ledger: &'a ConversationLedger,
    /// Where tool-call statistics are counted; `None` when the person turned them off (0408).
    pub(crate) friction: Option<&'a crate::agent::friction::FrictionStats>,
    /// Where proposed permission rules are counted and accepted (task 0409).
    pub(crate) learned: Option<crate::agent::learned_rules::LearningTooling<'a>>,
    /// The lessons the assistants learn and are given as hints (task 0410).
    pub(crate) lessons: Option<&'a std::sync::Arc<crate::agent::lessons::Lessons>>,
}

impl<'a> TerminalHost<'a> {
    /// The part every agent session shares.
    fn agent(&self) -> AgentTooling<'a> {
        AgentTooling {
            providers: self.providers,
            notes: self.notes,
            skills: self.skills,
            approvals: self.approvals,
            sources: self.sources,
            processes: self.processes,
            ledger: self.ledger,
            extensions: None,
            friction: self.friction,
            learned: self.learned,
            lessons: self.lessons,
        }
    }
}

/// The folder an `ask` works in: the session's root when the working folder lies inside it
/// (task 0343), else the working folder.
fn tools_folder(request: &TerminalAssistRequestDto) -> &str {
    let working = request.working_directory.as_str();
    match request.root.as_deref() {
        Some(root) if !root.is_empty() && within(root, working) => root,
        _ => working,
    }
}

/// Whether location `inner` is `outer` or lies inside it.
fn within(outer: &str, inner: &str) -> bool {
    let outer = outer.trim_end_matches('/');
    inner
        .strip_prefix(outer)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The files under a session's root, for `@` completion (task 0343).
pub(crate) async fn files(providers: &ProviderRegistry, root: &str) -> TerminalAssistFilesDto {
    commands::list_files(providers, root).await
}

/// The skills `/` can invoke in a folder (task 0343).
pub(crate) async fn skills(
    terminal: &TerminalHost<'_>,
    working_directory: &str,
) -> Vec<TerminalAssistSkillDto> {
    commands::list_skills(terminal, working_directory).await
}

/// A saved session as the terminal lists it (task 0354).
pub(crate) fn saved_session_dto(summary: saved::SavedSummary) -> TerminalSavedSessionDto {
    TerminalSavedSessionDto {
        id: summary.id,
        title: summary.title,
        folder: summary.folder,
        updated_at: summary.updated_at,
        questions: u32::try_from(summary.questions).unwrap_or(u32::MAX),
    }
}

/// Queues a message for a session's running request (task 0355). `false` when the message is
/// empty, too long, or the queue is full.
pub(crate) fn steer(sessions: &Sessions, id: &str, text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.chars().count() <= MAX_REQUEST_CHARS && sessions.steer(id, text)
}

/// Takes back a message queued for a session's running request before the model read it, so the
/// person can edit it instead. `false` when it was already read or was never queued.
pub(crate) fn withdraw(sessions: &Sessions, id: &str, text: &str) -> bool {
    sessions.withdraw_steering(id, text.trim())
}

/// Replaces a session's conversation with a summary (`/compact`, task 0343).
pub(crate) async fn compact(
    generator: &impl ChatGenerator,
    sessions: &Sessions,
    id: &str,
    records: Option<&crate::agent::notes::SessionRecords>,
) -> Result<(), ChatFailureDto> {
    let summary = commands::compact(generator, sessions, id).await?;
    if let (Some(records), Some(summary)) = (records, summary) {
        records::record_session(records, sessions, id, &summary).await;
    }
    Ok(())
}

pub(crate) use self::records::close;

/// Like [`reply`], and for an `ask` also reports each finished line of the answer, and each step,
/// to `on_event` while the model is still writing.
pub(crate) async fn reply_streaming(
    generator: &impl ChatGenerator,
    host: &TerminalHost<'_>,
    request: TerminalAssistRequestDto,
    on_event: &mut (dyn FnMut(TerminalAssistEventDto) + Send),
) -> Result<TerminalAssistReplyDto, ChatFailureDto> {
    if request.kind == TerminalAssistKindDto::Ask {
        return ask(generator, host, request, on_event).await;
    }
    let (system_prompt, user_prompt) = prompts(&request)?;
    let raw = generate(
        generator,
        system_prompt,
        (user_prompt, Vec::new()),
        Vec::new(),
        conversation_thinking(&request),
        &mut |_: &str| {},
    )
    .await?;
    let text = match request.kind {
        TerminalAssistKindDto::Command => first_command_line(&raw),
        _ => {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
    }
    .ok_or(ChatFailureDto::Empty)?;
    Ok(stopped(text, Vec::new()))
}

/// What `command` does, described by a model call that sees only the command and the scripts it
/// runs from `working_directory`, never a conversation (task 0364). `None` when it fails.
pub(crate) async fn describe_command(
    generator: &impl ChatGenerator,
    providers: &ProviderRegistry,
    command: &str,
    working_directory: &str,
) -> Option<String> {
    let side_calls = ModelSideCalls::new(generator, CancellationToken::new()).await;
    command_details::describe_command(command, providers, working_directory, &side_calls).await
}

/// The thinking effort the session chose (`/effort`), or the chat role's default.
fn conversation_thinking(request: &TerminalAssistRequestDto) -> ThinkingRequest {
    ThinkingRequest::Conversation(
        request
            .thinking
            .map(crate::agent::llm_profiles::thinking_from_dto),
    )
}

async fn generate(
    generator: &impl ChatGenerator,
    system_prompt: String,
    parts: (String, Vec<Message>),
    tools: Vec<ToolSpec>,
    thinking: ThinkingRequest,
    on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
) -> Result<String, ChatFailureDto> {
    generate_counted(generator, system_prompt, parts, tools, thinking, on_delta)
        .await
        .map(|(text, _)| text)
}

/// Like [`generate`], with the token counts the endpoint reported (task 0398).
async fn generate_counted(
    generator: &impl ChatGenerator,
    system_prompt: String,
    (user_prompt, followups): (String, Vec<Message>),
    tools: Vec<ToolSpec>,
    thinking: ThinkingRequest,
    on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
) -> Result<(String, Option<sendril_agent::TokenUsage>), ChatFailureDto> {
    let cancellation = CancellationToken::new();
    generator
        .generate_for_role_counted(
            LlmRole::Chat,
            LlmChatGeneration {
                followups,
                tools,
                system_prompt,
                user_prompt,
                images: Vec::new(),
                maximum_tokens: None,
                context_window: None,
                temperature: None,
                reply: ReplyFormat::Text,
                thinking,
            },
            &cancellation,
            on_delta,
        )
        .await
        .map_err(chat_failure)
}

/// A session question (see [`ask_turn`]). What the person sent during it but the model never saw
/// is dropped when it ends: the terminal still holds it and asks it as the next question.
async fn ask(
    generator: &impl ChatGenerator,
    terminal: &TerminalHost<'_>,
    request: TerminalAssistRequestDto,
    on_event: &mut (dyn FnMut(TerminalAssistEventDto) + Send),
) -> Result<TerminalAssistReplyDto, ChatFailureDto> {
    let id = request.session_id.clone();
    let folder = tools_folder(&request).to_owned();
    let reply = ask_turn(generator, terminal, request, on_event).await;
    if let Some(id) = id {
        terminal.sessions.drop_steering(&id);
        terminal.sessions.save(&id, &folder);
    }
    reply
}

/// A session question: remembers the turn, lets the model use read-only tools, and stops at a
/// command that needs the person's approval.
async fn ask_turn(
    generator: &impl ChatGenerator,
    terminal: &TerminalHost<'_>,
    request: TerminalAssistRequestDto,
    on_event: &mut (dyn FnMut(TerminalAssistEventDto) + Send),
) -> Result<TerminalAssistReplyDto, ChatFailureDto> {
    let (providers, sessions) = (terminal.providers, terminal.sessions);
    let id = request
        .session_id
        .as_deref()
        .filter(|id| {
            !id.is_empty()
                && id.chars().count() <= MAX_SESSION_ID_CHARS
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ':')
        })
        .ok_or(ChatFailureDto::InvalidRequest)?
        .to_owned();
    // The session's root, when the shell is still inside it, is the folder the tools may read.
    let folder = tools_folder(&request);
    // Session records (task 0358).
    let records = terminal.records;
    let question_text = match &request.tool_result {
        Some(_) => String::new(),
        None => request
            .request
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty() && text.chars().count() <= MAX_REQUEST_CHARS)
            .ok_or(ChatFailureDto::InvalidRequest)?
            .to_owned(),
    };
    // A continuation after an approval has no new question: the notes that matched the last one
    // still apply.
    let skills_question = if question_text.is_empty() {
        sessions.last_question(&id)
    } else {
        question_text.clone()
    };
    let policy = request_policy(
        &terminal.permissions,
        request.permission_mode,
        request.auto_approve,
    );
    // Calls are understood for every tool; the prompt describes `write_file` only when allowed.
    let mut session = AgentSession::open(
        generator,
        terminal.agent(),
        &[
            &sendril_agent::RunCommandPack,
            &sendril_agent::AskPersonPack,
        ],
        SessionSetup {
            folder,
            question: &skills_question,
            skill_scope: SkillScope::HostWide,
            allow_web: request.allow_web,
            allow_commands: terminal.permissions.allow_commands,
            run_code: terminal.permissions.run_code,
            web_search_url: &terminal.permissions.web_search_url,
            tool_search_threshold: terminal.tool_search_threshold,
            allow_file_changes: request.allow_file_writes,
            plan_mode: policy.mode == sendril_agent::PermissionMode::Plan,
            board_key: &id,
        },
    )
    .await;
    let mut log = StepLog::new(None);
    session.announce_source_notes(&mut log, &mut TerminalSink(&mut *on_event));

    let folder_key = request.working_directory.as_str();
    if let Some(result) = &request.tool_result {
        if sessions.render(&id).is_empty() {
            return Err(ChatFailureDto::InvalidRequest);
        }
        if result.declined {
            sessions.push_tool(
                &id,
                &format!(
                    "The person declined to run `{}`. Stop and wait for their next message.",
                    redact_secrets(&result.command)
                ),
            );
            return Ok(stopped(String::new(), log.into_steps()));
        }
        sessions.push_tool(&id, &command_result_text(result));
        if sessions.is_cancelled(&id) {
            return Ok(stopped(String::new(), log.into_steps()));
        }
    } else {
        let files = session.files();
        let files = attached_files(files.host(), files.documents(), &request.context.files).await;
        // The state goes in with the first question, and later only the parts that changed are
        // added: what was sent stays as it was, so a cached prompt prefix still matches and an
        // old command is never taken to have run in the new folder. Commands already sent in an
        // earlier turn are not sent again.
        let blocks = sessions.unsent_blocks(&id, &request.context.blocks);
        let state = sessions.state_update(&id, &state_sections(&request));
        let activity = render_activity(&blocks, &files);
        let skill = match request
            .skill
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        {
            Some(name) => {
                let invoked = commands::invoked_skill(
                    terminal,
                    folder,
                    crate::agent::agent_host::Invocation {
                        name,
                        arguments: &question_text,
                    },
                )
                .await;
                // An agent that lists its tools limits this turn to them (task 0400).
                if let Some(tools) = invoked
                    .as_ref()
                    .and_then(|invoked| invoked.only_tools.clone())
                {
                    session.limit_tools(&tools);
                }
                invoked.map_or_else(
                    || format!("There is no skill called `{}`.", name.trim()),
                    |invoked| invoked.text,
                )
            }
            None => String::new(),
        };
        let context = [state, activity, skill]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        sessions.push_person(&id, &question_text, &context);
    }

    let mut intro = ask_intro(session.calling());
    if folder != folder_key {
        intro.push_str(
            "\nThe working folder for read and edit tools is the session root. \
             The write_file tool creates a plain filename in the current shell directory \
             and returns its path relative to the session root.",
        );
    }
    let budget = session::conversation_budget(generator.context_window(LlmRole::Chat).await);
    let mut turn = AgentTurnHost::new(
        generator,
        TerminalStore {
            sessions,
            id: &id,
            budget,
            sent: StablePrefix::default(),
        },
        TurnSettings {
            system_prompt: session.system_prompt(&intro),
            tools: (session.calling(), session.tool_specs()),
            thinking: conversation_thinking(&request),
            images: Vec::new(),
            dialect: session.dialect(),
        },
        // The loop stops between calls (the session's stop flag); a call in flight is not aborted.
        CancellationToken::new(),
    );
    let compaction_model = ModelSideCalls::new(generator, CancellationToken::new())
        .await
        .stopped_when(|| sessions.is_cancelled(&id));
    let due = terminal
        .ledger
        .outgrew_window(&id, generator.context_window(LlmRole::Chat).await);
    compact_session(
        sessions,
        records,
        &id,
        (budget, due),
        &compaction_model,
        on_event,
        &mut log,
    )
    .await;
    let owner = ApprovalOwner::new(id.as_str());
    let grants = SessionGrants { sessions, id: &id };
    let scope = RunScope {
        working_directory: Some(folder_key),
        question: &question_text,
        allow_file_writes: request.allow_file_writes,
        policy,
        // Local pages are read only when the person named them in a question they typed (0365).
        named_hosts: crate::agent::agent_host::named_hosts(
            sessions.questions(&id).iter().map(String::as_str),
        ),
        owner: &owner,
        process_owner: &id,
        grants: &grants,
        cancellation: CancellationToken::new(),
        stopped: Some(Box::new(|| sessions.is_cancelled(&id))),
    };
    let outcome = session
        .run_reporting(
            generator,
            &mut turn,
            scope,
            &mut log,
            &mut TerminalSink(&mut *on_event),
        )
        .await?;
    let steps = log.into_steps();
    let interrupt = match outcome {
        TurnOutcome::Answered(text) => return Ok(stopped(text, steps)),
        TurnOutcome::Empty => return Err(ChatFailureDto::Empty),
        TurnOutcome::CutOff => return Err(ChatFailureDto::ReplyCutOff),
        TurnOutcome::Cancelled => return Ok(stopped(String::new(), steps)),
        TurnOutcome::Interrupted { call, interrupt } => {
            // What the person decides becomes this call's result.
            sessions.hold_call(&id, call);
            interrupt
        }
    };
    match interrupt {
        TerminalInterrupt::Note(proposal) => {
            sessions.push_tool(
                &id,
                "The note was shown to the person for review. Nothing is saved unless they \
                     save it.",
            );
            Ok(TerminalAssistReplyDto {
                note_proposal: Some(note_proposal_dto(proposal)),
                ..stopped(String::new(), steps)
            })
        }
        TerminalInterrupt::Question(question) => {
            // The question is the reply; the person's answer is their next message, so the call
            // is answered now and the answer is not taken for something else.
            sessions.push_tool(&id, &question.result_text());
            Ok(stopped(question.as_prose(), steps))
        }
        TerminalInterrupt::Command(command) => {
            // What the command does, for the approval (task 0364).
            let details =
                command_details::details(&command, providers, &request.working_directory).await;
            Ok(TerminalAssistReplyDto {
                run_command: Some(command.command),
                run_details: Some(details),
                ..stopped(String::new(), steps)
            })
        }
    }
}

/// Draws a terminal turn's events as terminal assistant events.
struct TerminalSink<'a>(&'a mut (dyn FnMut(TerminalAssistEventDto) + Send));

impl TurnSink for TerminalSink<'_> {
    fn line(&mut self, text: &str) {
        (self.0)(TerminalAssistEventDto::Line {
            text: text.to_owned(),
        });
    }
    fn step(&mut self, text: &str) {
        (self.0)(TerminalAssistEventDto::Step {
            text: text.to_owned(),
        });
    }
    fn progress(&mut self, text: &str) {
        (self.0)(TerminalAssistEventDto::Progress {
            text: text.to_owned(),
        });
    }
    fn steered(&mut self, text: &str) {
        (self.0)(TerminalAssistEventDto::Steered {
            text: text.to_owned(),
        });
    }
    fn approval(&mut self, approval: &sendril_agent::FileApproval) {
        (self.0)(TerminalAssistEventDto::Approval {
            approval: approval_dto(approval),
        });
    }
    fn file_changed(&mut self, change: &FileChange) {
        (self.0)(file_changed_event(change));
    }
}

/// The terminal's conversation: the session that holds it, read within the model's window.
struct TerminalStore<'a> {
    sessions: &'a Sessions,
    id: &'a str,
    /// How many bytes of conversation the model's window allows.
    budget: usize,
    /// What of the conversation was sent before, so each call extends the last (task 0465).
    sent: StablePrefix,
}

impl ConversationStore for TerminalStore<'_> {
    fn messages(&self) -> Vec<Message> {
        self.sent
            .view(&self.sessions.messages(self.id), self.budget)
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.sessions.push_reply(self.id, text, calls, reasoning);
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.sessions.push_result(self.id, call, text);
    }

    fn push_note(&mut self, text: &str) {
        self.sessions.push_note(self.id, text);
    }

    fn is_cancelled(&self) -> bool {
        self.sessions.is_cancelled(self.id)
    }

    fn raw(&self) -> Vec<Message> {
        self.sessions.messages(self.id)
    }

    fn budget(&self) -> usize {
        self.budget
    }

    fn replace_tail(&mut self, after: usize, expected_len: usize, tail: Vec<Message>) -> bool {
        let replaced = self
            .sessions
            .replace_tail(self.id, after, expected_len, tail);
        if replaced {
            self.sent.reset();
        }
        replaced
    }

    fn take_steering(&mut self) -> Vec<String> {
        self.sessions.take_steering(self.id)
    }
}

/// A terminal session to summarise (task 0353): the summary replaces the oldest turns and, when
/// the person opted in, is kept in the notes folder.
struct SessionCompaction<'a> {
    sessions: &'a Sessions,
    records: Option<&'a crate::agent::notes::SessionRecords>,
    id: &'a str,
}

#[async_trait]
impl CompactableConversation for SessionCompaction<'_> {
    fn history(&self) -> Vec<Message> {
        self.sessions.messages(self.id)
    }

    async fn store(&mut self, compaction: &sendril_agent::compact::Compaction) -> Option<usize> {
        let messages = self.history();
        self.sessions.replace_prefix(
            self.id,
            compaction.covered,
            messages.len(),
            compaction.message(),
        );
        if let Some(records) = self.records {
            records::record_session(records, self.sessions, self.id, &compaction.summary).await;
        }
        Some(sendril_agent::compact::visible_messages(
            &messages[..compaction.covered],
        ))
    }
}

/// Summarises the oldest exchanges of a session once the conversation passes most of its budget.
async fn compact_session(
    sessions: &Sessions,
    records: Option<&crate::agent::notes::SessionRecords>,
    id: &str,
    plan: (usize, bool),
    model: &dyn sendril_agent::SideModel,
    on_event: &mut (dyn FnMut(TerminalAssistEventDto) + Send),
    log: &mut StepLog,
) {
    let mut conversation = SessionCompaction {
        sessions,
        records,
        id,
    };
    // Progress goes straight to the terminal; the step goes through the log afterwards.
    let mut step_text = None;
    compact_if_needed(
        &mut conversation,
        plan,
        model,
        CompactionReport {
            progress: &mut || {
                on_event(TerminalAssistEventDto::Progress {
                    text: sendril_agent::compact::COMPACTION_PROGRESS.to_owned(),
                });
            },
            step: &mut |text| step_text = Some(text.to_owned()),
            cancelled: &|| false,
        },
    )
    .await;
    if let Some(step) = step_text {
        log.record(&mut TerminalSink(&mut *on_event), &step);
    }
}

/// The grants of one terminal session, which the shared file changes read and update.
struct SessionGrants<'a> {
    sessions: &'a Sessions,
    id: &'a str,
}

impl GrantAccess for SessionGrants<'_> {
    fn with(&self, access: &mut dyn FnMut(&mut Grants)) {
        self.sessions.with_grants(self.id, access);
    }
}

/// What the person is shown for a file that was written (task 0367).
fn file_changed_event(change: &FileChange) -> TerminalAssistEventDto {
    let (added, removed) = crate::agent::agent_host::line_counts(change);
    TerminalAssistEventDto::FileChanged {
        path: change.path.clone(),
        diff: change.diff.clone(),
        added,
        removed,
        created: change.before.is_none(),
    }
}

fn stopped(text: String, steps: Vec<String>) -> TerminalAssistReplyDto {
    TerminalAssistReplyDto {
        text,
        steps,
        run_command: None,
        note_proposal: None,
        run_details: None,
    }
}

fn command_result_text(result: &TerminalToolResultDto) -> String {
    let status = result
        .exit_code
        .map_or_else(|| "unknown".to_owned(), |code| code.to_string());
    let output = redact_secrets(newest_bytes(
        result.output.trim_end(),
        MAX_COMMAND_OUTPUT_BYTES,
    ));
    format!(
        "The person ran `{}`. Exit status {status}. Output:\n{output}",
        redact_secrets(&result.command)
    )
}

/// The files the person named with `@path`, read inside the working folder.
async fn attached_files(
    host: Option<&ToolHost>,
    documents: &Documents,
    names: &[String],
) -> Vec<AttachedFile> {
    let Some(host) = host else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for name in names.iter().take(MAX_ATTACHED_FILES) {
        let text = if is_document(name) {
            documents.read(host, name, 0).await.ok()
        } else {
            host.read_text(name).await
        };
        if let Some(text) = text {
            files.push(AttachedFile {
                name: name.clone(),
                text,
            });
        }
    }
    files
}

fn prompts(request: &TerminalAssistRequestDto) -> Result<(String, String), ChatFailureDto> {
    let context = render_context(request, &[]);
    match request.kind {
        TerminalAssistKindDto::Command => {
            let wanted = request
                .request
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty() && text.chars().count() <= MAX_REQUEST_CHARS)
                .ok_or(ChatFailureDto::InvalidRequest)?;
            Ok((
                COMMAND_PROMPT.to_owned(),
                format!("{context}\nRequest: {wanted}"),
            ))
        }
        TerminalAssistKindDto::Ask => Err(ChatFailureDto::InvalidRequest),
        TerminalAssistKindDto::Explain | TerminalAssistKindDto::Fix => {
            let transcript = request.transcript.trim();
            if transcript.is_empty() {
                return Err(ChatFailureDto::InvalidRequest);
            }
            let system = match request.kind {
                TerminalAssistKindDto::Fix => FIX_PROMPT,
                _ => EXPLAIN_PROMPT,
            };
            Ok((
                system.to_owned(),
                format!(
                    "{context}\nTerminal output:\n{}",
                    newest_bytes(transcript, MAX_TRANSCRIPT_BYTES)
                ),
            ))
        }
    }
}

/// The first non-empty line of a command answer, without code fences, prompts or backticks.
fn first_command_line(raw: &str) -> Option<String> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("```"))
        .map(|line| {
            let line = line.strip_prefix("$ ").unwrap_or(line);
            line.trim().trim_matches('`').trim().to_owned()
        })
        .find(|line| !line.is_empty())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex as StdMutex;

    use async_trait::async_trait;
    use fm_transport_dto::{TerminalContextDto, TerminalToolResultDto};
    use sendril_agent::{NoteProposal, NoteToolCall, ToolOutcome};

    use fm_transport_dto::FileApprovalDecisionDto;

    use super::*;
    use crate::agent::llm_profiles::LlmProfileError;

    fn skill_index() -> &'static Arc<SkillIndex> {
        static INDEX: std::sync::OnceLock<Arc<SkillIndex>> = std::sync::OnceLock::new();
        INDEX.get_or_init(|| Arc::new(SkillIndex::new()))
    }

    fn sources() -> &'static sendril_agent::SourceRegistry {
        static SOURCES: std::sync::OnceLock<sendril_agent::SourceRegistry> =
            std::sync::OnceLock::new();
        SOURCES.get_or_init(sendril_agent::SourceRegistry::new)
    }

    fn approvals() -> &'static ApprovalBroker {
        static BROKER: std::sync::OnceLock<ApprovalBroker> = std::sync::OnceLock::new();
        BROKER.get_or_init(ApprovalBroker::default)
    }

    fn processes() -> &'static crate::agent::agent_host::ProcessTable {
        static PROCESSES: std::sync::OnceLock<crate::agent::agent_host::ProcessTable> =
            std::sync::OnceLock::new();
        PROCESSES.get_or_init(crate::agent::agent_host::ProcessTable::default)
    }

    /// A fresh ledger for each case, so no test sees another's conversations.
    fn ledger() -> &'static crate::agent::agent_host::ConversationLedger {
        Box::leak(Box::default())
    }

    fn host<'a>(
        providers: &'a ProviderRegistry,
        sessions: &'a Sessions,
        notes: Option<&'a dyn NotesAccess>,
    ) -> TerminalHost<'a> {
        TerminalHost {
            providers,
            sessions,
            approvals: approvals(),
            sources: sources(),
            tool_search_threshold: fm_settings::DEFAULT_MCP_TOOL_SEARCH_THRESHOLD,
            notes,
            skills: skill_index(),
            records: None,
            permissions: fm_settings::AgentPermissionSettings::default(),
            processes: processes(),
            ledger: ledger(),
            friction: None,
            learned: None,
            lessons: None,
        }
    }

    async fn reply_in(
        generator: &impl ChatGenerator,
        providers: &ProviderRegistry,
        sessions: &Sessions,
        notes: Option<&dyn NotesAccess>,
        request: TerminalAssistRequestDto,
    ) -> Result<TerminalAssistReplyDto, ChatFailureDto> {
        super::reply(generator, &host(providers, sessions, notes), request).await
    }

    async fn reply_streaming_in(
        generator: &impl ChatGenerator,
        providers: &ProviderRegistry,
        sessions: &Sessions,
        notes: Option<&dyn NotesAccess>,
        request: TerminalAssistRequestDto,
        on_event: &mut (dyn FnMut(TerminalAssistEventDto) + Send),
    ) -> Result<TerminalAssistReplyDto, ChatFailureDto> {
        super::reply_streaming(
            generator,
            &host(providers, sessions, notes),
            request,
            on_event,
        )
        .await
    }

    enum Outcome {
        Text(&'static str),
        Consent,
        NoRole,
    }

    struct FakeGenerator {
        outcome: Outcome,
        /// Answers handed out first, one per call, before `outcome` applies.
        script: StdMutex<VecDeque<String>>,
        seen: StdMutex<Vec<(LlmRole, LlmChatGeneration)>>,
        /// Whether the endpoint takes tools natively.
        native: bool,
    }

    #[async_trait]
    impl ChatGenerator for FakeGenerator {
        async fn accepts_images(&self, _role: LlmRole) -> Result<bool, LlmProfileError> {
            Ok(false)
        }

        async fn native_tool_calling(&self, _role: LlmRole) -> bool {
            self.native
        }

        async fn generate_for_role(
            &self,
            role: LlmRole,
            generation: LlmChatGeneration,
            _cancellation: &CancellationToken,
            on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
        ) -> Result<String, LlmProfileError> {
            self.seen.lock().unwrap().push((role, generation));
            if let Some(text) = self.script.lock().unwrap().pop_front() {
                // Hand the text over in small pieces, as a streaming endpoint does.
                let mut rest = text.as_str();
                while !rest.is_empty() {
                    let mut end = rest.len().min(5);
                    while !rest.is_char_boundary(end) {
                        end += 1;
                    }
                    on_delta(&rest[..end]);
                    rest = &rest[end..];
                }
                return Ok(text);
            }
            match self.outcome {
                Outcome::Text(text) => Ok(text.to_owned()),
                Outcome::Consent => {
                    Err(LlmProfileError::ConsentRequired("api.example.test".into()))
                }
                Outcome::NoRole => Err(LlmProfileError::RoleNotAssigned),
            }
        }
    }

    fn generator(outcome: Outcome) -> FakeGenerator {
        FakeGenerator {
            outcome,
            script: StdMutex::new(VecDeque::new()),
            seen: StdMutex::new(Vec::new()),
            native: false,
        }
    }

    fn scripted(answers: &[&str]) -> FakeGenerator {
        let fake = generator(Outcome::Text("unscripted"));
        fake.script
            .lock()
            .unwrap()
            .extend(answers.iter().map(|answer| (*answer).to_owned()));
        fake
    }

    fn reply(
        fake: &FakeGenerator,
        request: TerminalAssistRequestDto,
    ) -> impl std::future::Future<Output = Result<TerminalAssistReplyDto, ChatFailureDto>> + '_
    {
        let sessions = Sessions::default();
        async move { reply_in(fake, &ProviderRegistry::new(), &sessions, None, request).await }
    }

    /// A project folder as a `file:` location and as the native path it names. A bare `/projects`
    /// has no drive letter, so on Windows it is not a local path (see CLAUDE.md).
    #[cfg(not(windows))]
    const PROJECT_URI: &str = "file:///projects/app";
    #[cfg(not(windows))]
    const PROJECT: &str = "/projects/app";
    #[cfg(windows)]
    const PROJECT_URI: &str = "file:///C:/projects/app";
    #[cfg(windows)]
    const PROJECT: &str = r"C:\projects\app";

    fn command(request: &str) -> TerminalAssistRequestDto {
        TerminalAssistRequestDto {
            kind: TerminalAssistKindDto::Command,
            transcript: String::new(),
            request: Some(request.to_owned()),
            working_directory: PROJECT_URI.to_owned(),
            root: None,
            skill: None,
            shell: Some("zsh".to_owned()),
            session_id: None,
            context: TerminalContextDto::default(),
            tool_result: None,
            allow_file_writes: false,
            auto_approve: false,
            permission_mode: None,
            workspace_id: None,
            thinking: None,
            allow_web: false,
        }
    }

    fn explain(transcript: &str, kind: TerminalAssistKindDto) -> TerminalAssistRequestDto {
        TerminalAssistRequestDto {
            kind,
            transcript: transcript.to_owned(),
            request: None,
            working_directory: PROJECT_URI.to_owned(),
            root: None,
            skill: None,
            shell: None,
            session_id: None,
            context: TerminalContextDto::default(),
            tool_result: None,
            allow_file_writes: false,
            auto_approve: false,
            permission_mode: None,
            workspace_id: None,
            thinking: None,
            allow_web: false,
        }
    }

    #[test]
    fn the_intro_points_at_the_listing_and_prefers_tools_over_ls() {
        assert!(ASK_INTRO.contains("already names every file"));
        assert!(ASK_INTRO.contains("never suggest a command"));
    }

    #[tokio::test]
    async fn a_command_answer_is_one_clean_line_asked_through_the_chat_role() {
        let fake = generator(Outcome::Text("```sh\n$ ls -la\n```"));
        let reply = reply(&fake, command("list files")).await.unwrap();

        assert_eq!(reply.text, "ls -la");
        let seen = fake.seen.lock().unwrap();
        let (role, generation) = &seen[0];
        assert_eq!(*role, LlmRole::Chat);
        assert!(generation.images.is_empty());
        assert!(generation.user_prompt.contains("Shell: zsh"));
        assert!(
            generation
                .user_prompt
                .contains(&format!("Working directory: {PROJECT}"))
        );
        assert!(generation.user_prompt.ends_with("Request: list files"));
    }

    #[tokio::test]
    async fn a_command_without_a_request_never_reaches_the_model() {
        let fake = generator(Outcome::Text("ls"));
        let mut request = command("");
        request.request = None;

        assert_eq!(
            reply(&fake, request).await,
            Err(ChatFailureDto::InvalidRequest)
        );
        assert!(fake.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_explanation_keeps_the_newest_output_when_the_transcript_is_long() {
        let transcript = format!("{}END", "a".repeat(MAX_TRANSCRIPT_BYTES * 2));
        let fake = generator(Outcome::Text("It failed."));

        let reply = reply(&fake, explain(&transcript, TerminalAssistKindDto::Explain))
            .await
            .unwrap();

        assert_eq!(reply.text, "It failed.");
        let seen = fake.seen.lock().unwrap();
        let prompt = &seen[0].1.user_prompt;
        assert!(prompt.ends_with("END"));
        assert!(prompt.len() < MAX_TRANSCRIPT_BYTES + 512);
    }

    #[tokio::test]
    async fn explaining_needs_terminal_output() {
        let fake = generator(Outcome::Text("unused"));

        assert_eq!(
            reply(&fake, explain("   \n", TerminalAssistKindDto::Fix)).await,
            Err(ChatFailureDto::InvalidRequest)
        );
        assert!(fake.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_fix_keeps_the_explanation_and_its_command_line() {
        let answer = "The path does not exist.\nCommand: mkdir -p build";
        let fake = generator(Outcome::Text(answer));

        let reply = reply(
            &fake,
            explain("make: build: No such file", TerminalAssistKindDto::Fix),
        )
        .await
        .unwrap();

        assert_eq!(reply.text, answer);
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen[0].1.system_prompt, FIX_PROMPT);
    }

    #[tokio::test]
    async fn an_empty_answer_is_an_empty_failure() {
        let blank = generator(Outcome::Text("   "));
        assert_eq!(
            reply(&blank, command("anything")).await,
            Err(ChatFailureDto::Empty)
        );

        let fences_only = generator(Outcome::Text("```\n```"));
        assert_eq!(
            reply(&fences_only, command("anything")).await,
            Err(ChatFailureDto::Empty)
        );
    }

    #[tokio::test]
    async fn consent_and_role_problems_are_reported_as_such() {
        assert_eq!(
            reply(&generator(Outcome::Consent), command("x")).await,
            Err(ChatFailureDto::ConsentRequired)
        );
        assert_eq!(
            reply(&generator(Outcome::NoRole), command("x")).await,
            Err(ChatFailureDto::RoleNotAssigned)
        );
    }

    // --- ask: sessions, tools and approval (task 0336) ---

    fn ask_request(
        session: &str,
        question: &str,
        directory: &std::path::Path,
    ) -> TerminalAssistRequestDto {
        TerminalAssistRequestDto {
            kind: TerminalAssistKindDto::Ask,
            transcript: String::new(),
            request: Some(question.to_owned()),
            working_directory: url::Url::from_directory_path(directory)
                .unwrap()
                .to_string(),
            root: None,
            skill: None,
            shell: Some("zsh".to_owned()),
            session_id: Some(session.to_owned()),
            context: TerminalContextDto::default(),
            tool_result: None,
            allow_file_writes: false,
            auto_approve: false,
            permission_mode: None,
            workspace_id: None,
            thinking: None,
            allow_web: false,
        }
    }

    async fn ask_in(
        fake: &FakeGenerator,
        sessions: &Sessions,
        request: TerminalAssistRequestDto,
    ) -> Result<TerminalAssistReplyDto, ChatFailureDto> {
        reply_in(fake, &ProviderRegistry::new(), sessions, None, request).await
    }

    #[tokio::test]
    async fn a_follow_up_in_the_same_session_sees_the_earlier_answer() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["It is a Rust project.", "Run cargo build."]);
        let sessions = Sessions::default();

        ask_in(
            &fake,
            &sessions,
            ask_request("t1", "what is this?", dir.path()),
        )
        .await
        .unwrap();
        let second = ask_in(
            &fake,
            &sessions,
            ask_request("t1", "how to build?", dir.path()),
        )
        .await
        .unwrap();

        assert_eq!(second.text, "Run cargo build.");
        let seen = fake.seen.lock().unwrap();
        let prompt = &seen[1].1.user_prompt;
        assert!(prompt.contains("Assistant: It is a Rust project."));
        assert!(prompt.ends_with("Person: how to build?\n\n"));
        assert!(seen[1].1.system_prompt.starts_with(ASK_INTRO));
    }

    #[tokio::test]
    async fn another_session_does_not_see_the_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["first", "second"]);
        let sessions = Sessions::default();
        ask_in(
            &fake,
            &sessions,
            ask_request("t1", "private question", dir.path()),
        )
        .await
        .unwrap();
        ask_in(&fake, &sessions, ask_request("t2", "hello", dir.path()))
            .await
            .unwrap();
        assert!(
            !fake.seen.lock().unwrap()[1]
                .1
                .user_prompt
                .contains("private question")
        );
    }

    #[tokio::test]
    async fn the_model_can_read_a_file_before_answering() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"read_file","path":"a.txt"}"#,
            "It says alpha.",
        ]);
        let sessions = Sessions::default();

        let reply = ask_in(
            &fake,
            &sessions,
            ask_request("t1", "what is in a.txt?", dir.path()),
        )
        .await
        .unwrap();

        assert_eq!(reply.text, "It says alpha.");
        assert_eq!(reply.steps, vec!["Read a.txt".to_owned()]);
        assert!(
            fake.seen.lock().unwrap()[1]
                .1
                .user_prompt
                .ends_with("Tool result:\nalpha\n\n")
        );
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_a_failed_call() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"read_file","path":"missing.txt"}"#,
            "There is no such file.",
        ]);
        let sessions = Sessions::default();

        let reply = ask_in(
            &fake,
            &sessions,
            ask_request("t1", "what is in missing.txt?", dir.path()),
        )
        .await
        .unwrap();

        // The model still reads the error; the typed outcome agrees with it (task 0412).
        assert!(
            fake.seen.lock().unwrap()[1]
                .1
                .user_prompt
                .contains("Tool result:\nError: ")
        );
        assert_eq!(
            reply.steps,
            vec![
                "Read missing.txt".to_owned(),
                "Tools: 1 of 1 call did not work: read_file (failed)".to_owned(),
            ]
        );
    }

    #[tokio::test]
    async fn a_summarised_file_stays_out_of_the_conversation() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("paper.md"), "The full text of the paper.").unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"summarize_file","path":"paper.md","focus":"decoys"}"#,
            "A short paper about decoys.",
            "Done: it is about decoys.",
        ]);
        let sessions = Sessions::default();
        let mut events = Vec::new();

        let reply = reply_streaming_in(
            &fake,
            &ProviderRegistry::new(),
            &sessions,
            None,
            ask_request("t1", "summarise paper.md", dir.path()),
            &mut |event| events.push(event),
        )
        .await
        .unwrap();

        assert_eq!(reply.text, "Done: it is about decoys.");
        assert_eq!(reply.steps, vec!["Summarised paper.md".to_owned()]);
        // The person sees what the tool is doing while it runs, then its step.
        let progress = |text: &str| TerminalAssistEventDto::Progress { text: text.into() };
        assert_eq!(
            events[..3],
            [
                progress("Reading paper.md"),
                progress("Summarising paper.md"),
                TerminalAssistEventDto::Step {
                    text: "Summarised paper.md".into()
                },
            ]
        );
        let seen = fake.seen.lock().unwrap();
        // The side call: a fresh context with the document, and no tools.
        let side = &seen[1].1;
        assert!(side.user_prompt.contains("Focus: decoys"));
        assert!(side.user_prompt.contains("The full text of the paper."));
        assert!(side.tools.is_empty() && side.followups.is_empty());
        assert!(!side.system_prompt.contains("summarize_file"));
        // The conversation only gets the summary.
        let next = &seen[2].1.user_prompt;
        assert!(next.contains("Summary of paper.md"), "{next}");
        assert!(next.contains("A short paper about decoys."));
        assert!(!next.contains("The full text of the paper."));
    }

    #[tokio::test]
    async fn a_command_waits_for_approval_and_its_result_continues_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"run_command","command":"cargo test","explanation":"Runs the tests."}"#,
            "The tests pass.",
        ]);
        let sessions = Sessions::default();

        let pending = ask_in(
            &fake,
            &sessions,
            ask_request("t1", "run the tests", dir.path()),
        )
        .await
        .unwrap();
        assert_eq!(pending.run_command.as_deref(), Some("cargo test"));
        assert_eq!(pending.text, "");

        let mut follow = ask_request("t1", "", dir.path());
        follow.request = None;
        follow.tool_result = Some(TerminalToolResultDto {
            command: "cargo test".into(),
            declined: false,
            exit_code: Some(0),
            output: "ok. 3 passed\nAPI_KEY=abc".into(),
        });
        let done = ask_in(&fake, &sessions, follow).await.unwrap();

        assert_eq!(done.text, "The tests pass.");
        let seen = fake.seen.lock().unwrap();
        let prompt = &seen[1].1.user_prompt;
        assert!(prompt.contains("Exit status 0. Output:\nok. 3 passed\nAPI_KEY=[redacted]"));
    }

    fn notes_records(dir: &std::path::Path) -> crate::agent::notes::SessionRecords {
        crate::agent::notes::SessionRecords::new(
            crate::agent::notes::test_registry(),
            crate::agent::notes::test_location(dir),
        )
    }

    fn session_files(dir: &std::path::Path) -> Vec<String> {
        std::fs::read_dir(dir.join("sessions"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn a_closed_session_with_an_answer_is_kept_as_a_record_and_one_without_is_not() {
        let notes = tempfile::tempdir().unwrap();
        let records = notes_records(notes.path());
        let sessions = Sessions::default();
        sessions.push_person("t", "where are the decoys?", "");
        sessions.push_assistant(
            "t",
            "",
            &[ToolCallRecord {
                id: "c1".into(),
                name: "read_file".into(),
                arguments: serde_json::json!({"path": "decoys/list.txt"}),
            }],
        );
        sessions.push_assistant("t", "In ./decoys.", &[]);
        sessions.save("t", "file:///work");
        let fake = Arc::new(scripted(&[
            "The person looked for decoy files; they are in ./decoys.",
        ]));
        close(
            fake.clone(),
            &sessions,
            "t",
            Some(notes_records(notes.path())),
        )
        .expect("summarised in the background")
        .await
        .unwrap();
        let files = session_files(notes.path());
        assert_eq!(files.len(), 1);
        let record = &files[0];
        assert!(
            record.contains("kind: session") && record.contains("host: terminal"),
            "{record}"
        );
        assert!(record.contains("they are in ./decoys."), "{record}");
        assert!(record.contains("- where are the decoys?\n"), "{record}");
        assert!(record.contains("`decoys/list.txt`"), "{record}");
        // The session is gone from memory.
        assert!(sessions.record_info("t").is_none());

        // No answer yet: nothing to remember, and no model call.
        sessions.push_person("u", "hello?", "");
        let silent = Arc::new(scripted(&[]));
        assert!(close(silent.clone(), &sessions, "u", Some(records)).is_none());
        assert_eq!(session_files(notes.path()).len(), 1);
        assert!(silent.seen.lock().unwrap().is_empty());
        assert!(sessions.record_info("u").is_none(), "closed at once");
    }

    #[tokio::test]
    async fn compacting_a_session_updates_its_record() {
        let notes = tempfile::tempdir().unwrap();
        let records = notes_records(notes.path());
        let sessions = Sessions::default();
        sessions.push_person("t", "what is this project?", "");
        sessions.push_assistant("t", "A Rust project.", &[]);
        let fake = scripted(&["SUMMARY: a Rust project.", "SUMMARY: a Rust file manager."]);
        compact(&fake, &sessions, "t", Some(&records))
            .await
            .unwrap();
        sessions.push_person("t", "and its name?", "");
        sessions.push_assistant("t", "Procyon.", &[]);
        compact(&fake, &sessions, "t", Some(&records))
            .await
            .unwrap();
        let files = session_files(notes.path());
        assert_eq!(files.len(), 1, "updated in place, not duplicated");
        assert!(files[0].contains("a Rust file manager"), "{}", files[0]);
        assert!(files[0].contains("- and its name?"), "{}", files[0]);
    }

    #[tokio::test]
    async fn web_fetch_is_offered_only_when_reading_the_web_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["No.", "Yes."]);
        let sessions = Sessions::default();
        ask_in(&fake, &sessions, ask_request("off", "hi", dir.path()))
            .await
            .unwrap();
        let mut on = ask_request("on", "hi", dir.path());
        on.allow_web = true;
        ask_in(&fake, &sessions, on).await.unwrap();
        let seen = fake.seen.lock().unwrap();
        let mentions = |index: usize| {
            let generation = &seen[index].1;
            generation.system_prompt.contains("web_fetch")
                || generation.tools.iter().any(|tool| tool.name == "web_fetch")
        };
        assert!(!mentions(0), "off: the model is not told about web_fetch");
        assert!(mentions(1), "on: web_fetch is offered");
    }

    #[tokio::test]
    async fn a_command_comes_with_its_explanation_and_the_script_it_runs() {
        let dir = tempfile::tempdir().unwrap();
        let script = "print(1)\n";
        std::fs::write(dir.path().join("count.py"), script).unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"run_command","command":"python3 count.py","explanation":"Prints one."}"#,
            // The separate description call.
            "It prints the number 1 and touches no files.",
        ]);
        let sessions = Sessions::default();
        let request = ask_request("t1", "count the secret things", dir.path());
        let working_directory = request.working_directory.clone();
        let reply = ask_in(&fake, &sessions, request).await.unwrap();
        let details = reply.run_details.unwrap();
        assert_eq!(details.explanation, "Prints one.");
        assert_eq!(details.scripts.len(), 1);
        assert_eq!(details.scripts[0].path, "count.py");
        assert_eq!(details.scripts[0].text, script);
        assert!(!details.scripts[0].truncated);
        // The backend alone judges the command and the script it read (task 0429).
        assert!(details.assessment.read_only);
        assert_eq!(details.assessment.danger, None);
        assert_eq!(details.assessment.effects.programs, ["python3"]);
        assert_eq!(details.assessment.effects.scripts.len(), 1);
        assert!(details.assessment.effects.scripts[0].known);
        assert!(details.assessment.effects.scripts[0].read_only);

        // What the command does comes from a call that sees only the command and its script:
        // not the question, the conversation or the assistant's own explanation.
        let description = describe_command(
            &fake,
            &ProviderRegistry::new(),
            "python3 count.py",
            &working_directory,
        )
        .await;
        assert_eq!(
            description.as_deref(),
            Some("It prints the number 1 and touches no files.")
        );
        let seen = fake.seen.lock().unwrap();
        let call = &seen.last().unwrap().1;
        let sent = format!("{}{}", call.system_prompt, call.user_prompt);
        assert!(
            sent.contains("python3 count.py") && sent.contains("print(1)"),
            "{sent}"
        );
        assert!(!sent.contains("secret things"), "{sent}");
        assert!(!sent.contains("Prints one."), "{sent}");
        assert!(call.followups.is_empty());
    }

    /// Task 0429: whether a command asks even in auto-approve mode, and whether it may run without
    /// asking at all, is the backend's verdict, worked out against the shell's working folder.
    #[tokio::test]
    async fn a_command_comes_with_the_backends_danger_and_read_only_verdicts() {
        use fm_transport_dto::CommandDangerKindDto::{Privilege, WorkingFolder};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("count.py"), "print(1)\n").unwrap();
        std::fs::write(
            dir.path().join("wipe.py"),
            "import shutil\nshutil.rmtree('x')\n",
        )
        .unwrap();
        let folder = url::Url::from_directory_path(dir.path())
            .unwrap()
            .to_string();
        let providers = local_providers();
        for (line, danger, read_only) in [
            ("ls -la", None, true),
            ("python3 count.py", None, true),
            ("python3 wipe.py", None, false),
            ("python3 missing.py", None, false),
            ("rm -rf build", None, false),
            ("rm -rf .", Some(WorkingFolder), false),
            ("sudo ls", Some(Privilege), false),
        ] {
            let request = sendril_agent::CommandRequest {
                command: line.to_owned(),
                explanation: "Does it.".to_owned(),
            };
            let details = super::command_details::details(&request, &providers, &folder).await;
            assert_eq!(details.assessment.danger, danger, "{line}");
            assert_eq!(details.assessment.read_only, read_only, "{line}");
        }
        // A folder on another machine is judged without this computer's home.
        let request = sendril_agent::CommandRequest {
            command: "rm -rf /home/ann".to_owned(),
            explanation: String::new(),
        };
        let remote =
            super::command_details::details(&request, &providers, "sftp://host/home/ann/app").await;
        assert!(remote.assessment.danger.is_some());
    }

    #[tokio::test]
    async fn a_message_sent_while_the_assistant_works_is_answered_before_it_stops() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"run_command","command":"cargo test","explanation":"Runs the tests."}"#,
            "The tests pass.",
            "The tests pass, and the build is clean too.",
        ]);
        let sessions = Sessions::default();
        ask_in(
            &fake,
            &sessions,
            ask_request("t1", "run the tests", dir.path()),
        )
        .await
        .unwrap();
        assert!(steer(&sessions, "t1", "  check the build too  "));
        assert!(!steer(&sessions, "t1", "   "));

        let mut follow = ask_request("t1", "", dir.path());
        follow.request = None;
        follow.tool_result = Some(TerminalToolResultDto {
            command: "cargo test".into(),
            declined: false,
            exit_code: Some(0),
            output: "ok".into(),
        });
        let mut events = Vec::new();
        let done = reply_streaming_in(
            &fake,
            &ProviderRegistry::new(),
            &sessions,
            None,
            follow,
            &mut |event| events.push(event),
        )
        .await
        .unwrap();
        assert_eq!(done.text, "The tests pass, and the build is clean too.");
        assert!(events.contains(&TerminalAssistEventDto::Steered {
            text: "check the build too".into()
        }));
        assert!(
            sessions
                .render("t1")
                .contains("Person: check the build too")
        );
    }

    #[tokio::test]
    async fn a_long_session_is_summarised_before_the_model_is_asked() {
        let dir = tempfile::tempdir().unwrap();
        let sessions = Sessions::default();
        for index in 0..20 {
            sessions.push_person("t", &format!("question {index} {}", "q".repeat(600)), "");
            sessions.push_assistant("t", &format!("answer {index} {}", "a".repeat(600)), &[]);
        }
        let before = sessions.messages("t").len();
        let fake = scripted(&["The person asked twenty questions.", "Here you go."]);
        let mut events = Vec::new();
        let reply = reply_streaming_in(
            &fake,
            &ProviderRegistry::new(),
            &sessions,
            None,
            ask_request("t", "and now?", dir.path()),
            &mut |event| events.push(event),
        )
        .await
        .unwrap();

        assert_eq!(reply.text, "Here you go.");
        let step = reply
            .steps
            .iter()
            .find(|step| step.starts_with("Summarised "))
            .expect("a compaction step");
        assert!(step.ends_with("earlier messages"), "{step}");
        let messages = sessions.messages("t");
        assert!(messages.len() < before);
        assert!(matches!(&messages[0], Message::Note(text)
            if text.contains("The person asked twenty questions.")));
        // The model was asked with the summary in place of the oldest questions.
        let seen = fake.seen.lock().unwrap();
        let prompt = &seen[1].1.user_prompt;
        assert!(
            prompt.contains("The person asked twenty questions."),
            "{prompt}"
        );
        assert!(!prompt.contains("question 0 "), "{prompt}");
        assert!(prompt.contains("and now?"));
    }

    #[test]
    fn the_steering_queue_is_bounded_and_cleared_by_a_stop() {
        let sessions = Sessions::default();
        for index in 0..session::MAX_STEERING {
            assert!(steer(&sessions, "t", &format!("m{index}")));
        }
        assert!(!steer(&sessions, "t", "one too many"));
        sessions.cancel("t");
        assert!(steer(&sessions, "t", "after the stop"));
    }

    #[test]
    fn a_queued_steering_message_can_be_taken_back_until_it_is_read() {
        let sessions = Sessions::default();
        assert!(steer(&sessions, "t", "skip the PDFs"));
        assert!(steer(&sessions, "t", "and the images"));
        assert!(withdraw(&sessions, "t", "  skip the PDFs "));
        // Gone once taken back, so a second take-back finds nothing.
        assert!(!withdraw(&sessions, "t", "skip the PDFs"));
        // The model reads only what is still queued.
        assert_eq!(
            sessions.take_steering("t"),
            vec!["and the images".to_owned()]
        );
        assert!(!withdraw(&sessions, "t", "and the images"));
    }

    #[tokio::test]
    async fn declining_a_command_stops_without_asking_the_model_again() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"run_command","command":"rm -rf build","explanation":"Deletes the build folder."}"#,
        ]);
        let sessions = Sessions::default();
        ask_in(&fake, &sessions, ask_request("t1", "clean", dir.path()))
            .await
            .unwrap();

        let mut decline = ask_request("t1", "", dir.path());
        decline.request = None;
        decline.tool_result = Some(TerminalToolResultDto {
            command: "rm -rf build".into(),
            declined: true,
            exit_code: None,
            output: String::new(),
        });
        let reply = ask_in(&fake, &sessions, decline).await.unwrap();

        assert_eq!(reply.text, "");
        assert_eq!(reply.run_command, None);
        assert_eq!(fake.seen.lock().unwrap().len(), 1);
        assert!(
            sessions
                .render("t1")
                .contains("declined to run `rm -rf build`")
        );
    }

    #[tokio::test]
    async fn a_long_answer_keeps_the_complete_command_in_the_reply_and_session() {
        let dir = tempfile::tempdir().unwrap();
        let command = format!("python3 -c \"print('{}')\"", "x".repeat(16 * 1024));
        let answer = format!("Here is the command.\n\nCommand: {command}");
        let fake = scripted(&[&answer]);
        let sessions = Sessions::default();
        let reply = ask_in(&fake, &sessions, ask_request("t", "show it", dir.path()))
            .await
            .unwrap();
        assert_eq!(reply.text, answer);
        assert!(sessions.render("t").contains(&answer));
        assert_eq!(
            first_command_line(&command).as_deref(),
            Some(command.as_str())
        );
    }

    #[tokio::test]
    async fn a_long_turn_with_distinct_calls_can_finish() {
        let dir = tempfile::tempdir().unwrap();
        let calls: Vec<_> = (0..20)
            .map(|index| {
                let path = format!("part-{index}");
                std::fs::create_dir(dir.path().join(&path)).unwrap();
                sendril_agent::protocol::tool_call_line(
                    None,
                    "list_dir",
                    &serde_json::json!({ "path": path }),
                )
            })
            .collect();
        let script: Vec<_> = calls.iter().map(String::as_str).chain(["done"]).collect();
        let fake = scripted(&script);
        let sessions = Sessions::default();

        let reply = ask_in(
            &fake,
            &sessions,
            ask_request("t1", "list folders", dir.path()),
        )
        .await
        .unwrap();
        assert_eq!(reply.text, "done");
        assert_eq!(reply.steps.len(), 20);
    }

    #[tokio::test]
    async fn a_repeated_tool_call_stops_and_explains_why() {
        let dir = tempfile::tempdir().unwrap();
        let repeated = r#"TOOL {"tool":"list_dir","path":"."}"#;
        let fake = scripted(&[repeated; 4]);
        let sessions = Sessions::default();

        let reply = ask_in(
            &fake,
            &sessions,
            ask_request("t1", "list folders", dir.path()),
        )
        .await
        .unwrap();
        assert_eq!(
            reply.text,
            "Stopped after repeated calls to list_dir returned the same result."
        );
        assert_eq!(reply.steps.len(), 5);
        // The refused fourth call is named in the tool line kept with the reply (task 0412).
        assert_eq!(
            reply.steps.last().map(String::as_str),
            Some("Tools: 1 of 4 calls did not work: list_dir (repeated)")
        );
        assert_eq!(fake.seen.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn named_files_are_attached_from_the_working_folder_only() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        let fake = scripted(&["ok"]);
        let sessions = Sessions::default();
        let mut request = ask_request("t1", "explain @a.txt", dir.path());
        request.context.files = vec!["a.txt".into(), "../outside".into()];

        ask_in(&fake, &sessions, request).await.unwrap();

        let prompt = fake.seen.lock().unwrap()[0].1.user_prompt.clone();
        assert!(prompt.contains("File a.txt:\nalpha"));
        assert!(!prompt.contains("outside"));
    }

    #[tokio::test]
    async fn an_ask_needs_a_valid_session_and_a_question() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["unused"]);
        let sessions = Sessions::default();

        let mut no_session = ask_request("t1", "q", dir.path());
        no_session.session_id = None;
        assert_eq!(
            ask_in(&fake, &sessions, no_session).await,
            Err(ChatFailureDto::InvalidRequest)
        );
        assert_eq!(
            ask_in(&fake, &sessions, ask_request("bad id!", "q", dir.path())).await,
            Err(ChatFailureDto::InvalidRequest)
        );
        assert_eq!(
            ask_in(&fake, &sessions, ask_request("t1", "  ", dir.path())).await,
            Err(ChatFailureDto::InvalidRequest)
        );
        let mut orphan = ask_request("t9", "", dir.path());
        orphan.request = None;
        orphan.tool_result = Some(TerminalToolResultDto {
            command: "ls".into(),
            declined: false,
            exit_code: Some(0),
            output: String::new(),
        });
        assert_eq!(
            ask_in(&fake, &sessions, orphan).await,
            Err(ChatFailureDto::InvalidRequest)
        );
        assert!(fake.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_follow_up_repeats_neither_the_state_nor_commands_already_sent() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["first", "second"]);
        let sessions = Sessions::default();
        let block = fm_transport_dto::TerminalBlockDto {
            command: "make".into(),
            exit_code: 2,
            output: "UNIQUE-OUTPUT".into(),
        };
        let mut one = ask_request("t1", "why?", dir.path());
        one.context.blocks = vec![block.clone()];
        ask_in(&fake, &sessions, one).await.unwrap();
        let mut two = ask_request("t1", "and now?", dir.path());
        two.context.blocks = vec![block];
        ask_in(&fake, &sessions, two).await.unwrap();

        let prompt = fake.seen.lock().unwrap()[1].1.user_prompt.clone();
        assert_eq!(prompt.matches("UNIQUE-OUTPUT").count(), 1);
        assert_eq!(prompt.matches("Working directory").count(), 1);
        assert!(prompt.starts_with("Context attached by the person:\nTerminal state:\n"));
        assert!(prompt.contains("Person: why?"));
        assert!(prompt.ends_with("Person: and now?\n\n"));
    }

    /// Talks to a real OpenAI-compatible endpoint with `curl`, native tools on.
    struct LiveGenerator {
        url: String,
        model: String,
    }

    #[async_trait]
    impl ChatGenerator for LiveGenerator {
        async fn accepts_images(&self, _role: LlmRole) -> Result<bool, LlmProfileError> {
            Ok(false)
        }

        async fn native_tool_calling(&self, _role: LlmRole) -> bool {
            true
        }

        async fn context_window(&self, _role: LlmRole) -> Option<u32> {
            Some(262_144)
        }

        async fn generate_for_role(
            &self,
            _role: LlmRole,
            generation: LlmChatGeneration,
            _cancellation: &CancellationToken,
            _on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
        ) -> Result<String, LlmProfileError> {
            let tools: Vec<serde_json::Value> = generation
                .tools
                .iter()
                .map(|tool| {
                    serde_json::json!({"type": "function", "function": {
                        "name": tool.name, "description": tool.description,
                        "parameters": tool.schema}})
                })
                .collect();
            let body = serde_json::json!({
                "model": self.model,
                "messages": [
                    {"role": "system", "content": generation.system_prompt},
                    {"role": "user", "content": generation.user_prompt}],
                "tools": tools, "temperature": 0.2, "max_tokens": 1024});
            let output = std::process::Command::new("curl")
                .args([
                    "-s",
                    "-m",
                    "300",
                    "-H",
                    "Content-Type: application/json",
                    "-d",
                ])
                .arg(body.to_string())
                .arg(&self.url)
                .output()
                .expect("curl");
            let reply: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
            let message = &reply["choices"][0]["message"];
            let mut lines: Vec<String> = vec![message["content"].as_str().unwrap_or("").to_owned()];
            for call in message["tool_calls"].as_array().into_iter().flatten() {
                let mut args: serde_json::Value =
                    serde_json::from_str(call["function"]["arguments"].as_str().unwrap_or("{}"))
                        .unwrap_or_default();
                args["tool"] = call["function"]["name"].clone();
                lines.push(format!("TOOL {args}"));
            }
            Ok(lines.join("\n"))
        }
    }

    /// Run by hand against a live model:
    /// `LIVE_LLM_URL=http://127.0.0.1:8000/v1/chat/completions LIVE_LLM_MODEL=... cargo nextest
    /// run -p fm-application live_model_summarises_a_folder --run-ignored all --no-capture`.
    #[tokio::test]
    #[ignore = "needs a live model"]
    async fn live_model_summarises_a_folder_into_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        std::fs::create_dir(&work).unwrap();
        let count: usize = std::env::var("LIVE_FILES")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(4);
        for i in 1..=count {
            let body = format!("Topic {i} covers aspect {i} of the subject, with point item-{i}. ");
            std::fs::write(
                work.join(format!("doc{i}.md")),
                format!("# Doc {i}\n\n{}\n", body.repeat(60)),
            )
            .unwrap();
        }
        std::fs::copy(work.join("doc1.md"), work.join("doc1-copy.md")).unwrap();
        let fake = LiveGenerator {
            url: std::env::var("LIVE_LLM_URL").expect("LIVE_LLM_URL"),
            model: std::env::var("LIVE_LLM_MODEL").expect("LIVE_LLM_MODEL"),
        };
        let sessions = Sessions::default();
        let mut request = ask_request(
            "live",
            "Summarize all unique files in this folder into summaries.md",
            &work,
        );
        request.allow_file_writes = true;
        let (reply, _) = ask_answering(
            &fake,
            &sessions,
            request,
            &[FileApprovalDecisionDto::ThisSession],
        )
        .await;
        println!("steps: {:?}\ntext: {}", reply.steps, reply.text);
        let written = work.join("summaries.md");
        println!("written: {:?}", std::fs::read_to_string(written));
    }

    #[tokio::test]
    async fn a_new_folder_adds_its_state_and_keeps_the_old_one_in_place() {
        let first_dir = tempfile::tempdir().unwrap();
        let second_dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["first", "second"]);
        let sessions = Sessions::default();
        std::fs::write(first_dir.path().join("old.txt"), "x").unwrap();
        std::fs::write(second_dir.path().join("new.txt"), "x").unwrap();
        let one = ask_request("t1", "here?", first_dir.path());
        ask_in(&fake, &sessions, one).await.unwrap();
        let two = ask_request("t1", "now?", second_dir.path());
        ask_in(&fake, &sessions, two).await.unwrap();

        let seen = fake.seen.lock().unwrap();
        let first_prompt = &seen[0].1.user_prompt;
        let second_prompt = &seen[1].1.user_prompt;
        // What was sent before stays exactly as it was, so a cached prompt prefix still matches.
        assert!(second_prompt.starts_with(first_prompt.as_str()));
        assert!(second_prompt.contains("- old.txt"));
        assert!(second_prompt.contains("Terminal state changed:\n"));
        assert!(second_prompt.contains("- new.txt"));
        assert_eq!(second_prompt.matches("Working directory").count(), 2);
    }

    #[tokio::test]
    async fn the_answer_streams_line_by_line_with_steps_and_without_tool_calls() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            "Looking.\nTOOL {\"tool\":\"list_dir\",\"path\":\".\"}",
            "Done.\n- a\n- b",
        ]);
        let sessions = Sessions::default();
        let mut events = Vec::new();

        let reply = reply_streaming_in(
            &fake,
            &ProviderRegistry::new(),
            &sessions,
            None,
            ask_request("t1", "what is here?", dir.path()),
            &mut |event| events.push(event),
        )
        .await
        .unwrap();

        let line = |text: &str| TerminalAssistEventDto::Line { text: text.into() };
        assert_eq!(
            events,
            [
                line("Looking."),
                TerminalAssistEventDto::Step {
                    text: "Listed .".into()
                },
                line("Done."),
                line("- a"),
                line("- b"),
            ]
        );
        assert_eq!(reply.text, "Done.\n- a\n- b");
    }

    #[tokio::test]
    async fn a_held_line_that_was_not_a_tool_call_is_shown_at_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["Config:\n{\"name\": \"x\"}\nthat is all"]);
        let sessions = Sessions::default();
        let mut events = Vec::new();

        reply_streaming_in(
            &fake,
            &ProviderRegistry::new(),
            &sessions,
            None,
            ask_request("t1", "show", dir.path()),
            &mut |event| events.push(event),
        )
        .await
        .unwrap();

        let texts: Vec<String> = events
            .into_iter()
            .map(|event| match event {
                TerminalAssistEventDto::Line { text }
                | TerminalAssistEventDto::Step { text }
                | TerminalAssistEventDto::Progress { text }
                | TerminalAssistEventDto::Steered { text } => text,
                TerminalAssistEventDto::FileChanged { path, .. } => path,
                TerminalAssistEventDto::Approval { approval } => approval.path,
            })
            .collect();
        assert_eq!(texts, ["Config:", "{\"name\": \"x\"}", "that is all"]);
    }

    // --- notes tools (task 0337) ---

    struct FakeNotes {
        calls: StdMutex<Vec<NoteToolCall>>,
    }

    #[async_trait]
    impl NotesAccess for FakeNotes {
        async fn run(&self, call: NoteToolCall) -> ToolOutcome<NoteProposal> {
            self.calls.lock().unwrap().push(call.clone());
            match call {
                NoteToolCall::Search { query, .. } => ToolOutcome::output(
                    format!("Searched notes for {query}"),
                    "1. ops/nginx.md: Replace nginx certificate",
                ),
                NoteToolCall::Read { path } => ToolOutcome::output(
                    format!("Read note {path}"),
                    "NOTE-BODY: sudo cp fullchain.pem /etc/nginx/",
                ),
                NoteToolCall::Propose { path, content, .. } => {
                    ToolOutcome::Interrupt(NoteProposal {
                        path,
                        title: "T".into(),
                        file_name: "t.md".into(),
                        tags: Vec::new(),
                        content,
                        redactions: 0,
                    })
                }
            }
        }
    }

    fn fake_notes() -> FakeNotes {
        FakeNotes {
            calls: StdMutex::new(Vec::new()),
        }
    }

    async fn ask_with_notes(
        fake: &FakeGenerator,
        sessions: &Sessions,
        notes: Option<&dyn NotesAccess>,
        request: TerminalAssistRequestDto,
    ) -> Result<TerminalAssistReplyDto, ChatFailureDto> {
        reply_in(fake, &ProviderRegistry::new(), sessions, notes, request).await
    }

    #[tokio::test]
    async fn the_model_can_search_and_read_notes_before_answering() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"search_notes","query":"nginx certificate"}"#,
            r#"TOOL {"tool":"read_note","path":"ops/nginx.md"}"#,
            "Copy the chain as your note says.",
        ]);
        let notes = fake_notes();
        let sessions = Sessions::default();

        let reply = ask_with_notes(
            &fake,
            &sessions,
            Some(&notes),
            ask_request("t1", "how do I replace the nginx cert?", dir.path()),
        )
        .await
        .unwrap();

        assert_eq!(reply.text, "Copy the chain as your note says.");
        assert_eq!(
            reply.steps,
            [
                "Searched notes for nginx certificate",
                "Read note ops/nginx.md"
            ]
        );
        assert_eq!(
            *notes.calls.lock().unwrap(),
            [
                NoteToolCall::Search {
                    query: "nginx certificate".into(),
                    limit: None,
                    kind: None,
                },
                NoteToolCall::Read {
                    path: "ops/nginx.md".into()
                }
            ]
        );
        let seen = fake.seen.lock().unwrap();
        assert!(seen[0].1.system_prompt.contains("search_notes"));
        assert!(seen[2].1.user_prompt.contains("NOTE-BODY"));
    }

    #[tokio::test]
    async fn a_proposed_note_ends_the_turn_for_review() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            r##"TOOL {"tool":"propose_note_update","path":"ops/nginx.md","content":"# New"}"##,
            "never asked",
        ]);
        let notes = fake_notes();
        let sessions = Sessions::default();

        let reply = ask_with_notes(
            &fake,
            &sessions,
            Some(&notes),
            ask_request("t1", "update my nginx note", dir.path()),
        )
        .await
        .unwrap();

        let proposal = reply.note_proposal.expect("a proposal");
        assert_eq!(proposal.path.as_deref(), Some("ops/nginx.md"));
        assert_eq!(proposal.draft.content, "# New");
        assert_eq!(reply.text, "");
        assert_eq!(reply.run_command, None);
        assert_eq!(fake.seen.lock().unwrap().len(), 1);
        assert!(
            sessions
                .render("t1")
                .contains("shown to the person for review")
        );
    }

    #[tokio::test]
    async fn without_notes_the_model_is_told_and_continues() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"search_notes","query":"csr"}"#,
            "I could not look at your notes.",
        ]);
        let sessions = Sessions::default();

        let reply = ask_with_notes(
            &fake,
            &sessions,
            None,
            ask_request("t1", "csr?", dir.path()),
        )
        .await
        .unwrap();

        assert_eq!(reply.text, "I could not look at your notes.");
        assert!(
            fake.seen.lock().unwrap()[1]
                .1
                .user_prompt
                .contains("Error: notes are not available here.")
        );
    }

    fn local_providers() -> ProviderRegistry {
        let mut registry = ProviderRegistry::new();
        registry.register(std::sync::Arc::new(
            fm_vfs_local::LocalFileSystemProvider::new(),
        ));
        registry
    }

    fn writing_request(
        session: &str,
        question: &str,
        directory: &std::path::Path,
    ) -> TerminalAssistRequestDto {
        TerminalAssistRequestDto {
            allow_file_writes: true,
            auto_approve: false,
            permission_mode: None,
            ..ask_request(session, question, directory)
        }
    }

    async fn ask_local(
        fake: &FakeGenerator,
        sessions: &Sessions,
        request: TerminalAssistRequestDto,
    ) -> TerminalAssistReplyDto {
        reply_in(fake, &local_providers(), sessions, None, request)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn an_invoked_skill_goes_with_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join(".claude/skills/release");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(
            skill.join("SKILL.md"),
            "---\ndescription: Releases\n---\nBump, tag, push.",
        )
        .unwrap();
        let fake = scripted(&["Done."]);
        let sessions = Sessions::default();
        let request = TerminalAssistRequestDto {
            skill: Some("release".to_owned()),
            ..ask_request("t", "do it", dir.path())
        };
        ask_local(&fake, &sessions, request).await;
        let prompt = fake.seen.lock().unwrap()[0].1.user_prompt.clone();
        assert!(prompt.contains("invoked the skill `release`"), "{prompt}");
        assert!(prompt.contains("Bump, tag, push."), "{prompt}");

        let request = TerminalAssistRequestDto {
            skill: Some("missing".to_owned()),
            ..ask_request("t2", "do it", dir.path())
        };
        let fake = scripted(&["Done."]);
        ask_local(&fake, &sessions, request).await;
        let prompt = fake.seen.lock().unwrap()[0].1.user_prompt.clone();
        assert!(
            prompt.contains("There is no skill called `missing`."),
            "{prompt}"
        );
    }

    #[tokio::test]
    async fn the_session_root_is_the_tools_folder_while_the_shell_is_inside_it() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(dir.path().join("top.txt"), "from the root").unwrap();
        let root = url::Url::from_directory_path(dir.path())
            .unwrap()
            .to_string();
        let fake = scripted(&[r#"TOOL {"tool":"read_file","path":"top.txt"}"#, "ok"]);
        let sessions = Sessions::default();
        let request = TerminalAssistRequestDto {
            root: Some(root.clone()),
            ..ask_request("t", "read it", &sub)
        };
        ask_local(&fake, &sessions, request).await;
        assert!(sessions.render("t").contains("from the root"));

        // Outside the root, the working folder is used.
        let elsewhere = tempfile::tempdir().unwrap();
        let fake = scripted(&[r#"TOOL {"tool":"read_file","path":"top.txt"}"#, "ok"]);
        let request = TerminalAssistRequestDto {
            root: Some(root),
            ..ask_request("t2", "read it", elsewhere.path())
        };
        ask_local(&fake, &sessions, request).await;
        assert!(!sessions.render("t2").contains("from the root"));
    }

    #[test]
    fn a_location_is_within_its_root_only_at_a_folder_boundary() {
        assert!(within("file:///a/b/", "file:///a/b/c/"));
        assert!(within("file:///a/b", "file:///a/b"));
        assert!(!within("file:///a/b", "file:///a/bc"));
    }

    #[tokio::test]
    async fn compacting_replaces_the_conversation_with_the_summary() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["It is a Rust project.", "SUMMARY: a Rust project."]);
        let sessions = Sessions::default();
        ask_local(
            &fake,
            &sessions,
            ask_request("t", "what is this?", dir.path()),
        )
        .await;
        compact(&fake, &sessions, "t", None).await.unwrap();
        let rendered = sessions.render("t");
        assert!(rendered.contains("SUMMARY: a Rust project."), "{rendered}");
        assert!(!rendered.contains("what is this?"), "{rendered}");
        // Nothing to compact is not an error.
        compact(&fake, &sessions, "unknown", None).await.unwrap();
    }

    const WRITE_A: &str = r##"TOOL {"tool":"write_file","path":"a.md","content":"# A"}"##;
    const WRITE_B: &str = r##"TOOL {"tool":"write_file","path":"b.md","content":"# B"}"##;
    const YES: FileApprovalDecisionDto = FileApprovalDecisionDto::ThisQuestion;
    const NO: FileApprovalDecisionDto = FileApprovalDecisionDto::Decline;

    /// Asks like the terminal does and answers each approval as it arrives from `answers` (the
    /// last one repeats; declines when there is none). Returns the reply and every event.
    async fn ask_answering(
        generator: &impl ChatGenerator,
        sessions: &Sessions,
        request: TerminalAssistRequestDto,
        answers: &[FileApprovalDecisionDto],
    ) -> (TerminalAssistReplyDto, Vec<TerminalAssistEventDto>) {
        answering_with(generator, sessions, request, answers, &mut |_| {}).await
    }

    /// [`ask_answering`], also calling `on_approval` with each approval before it is answered.
    async fn answering_with(
        generator: &impl ChatGenerator,
        sessions: &Sessions,
        request: TerminalAssistRequestDto,
        answers: &[FileApprovalDecisionDto],
        on_approval: &mut (dyn FnMut(&fm_transport_dto::FileApprovalDto) + Send),
    ) -> (TerminalAssistReplyDto, Vec<TerminalAssistEventDto>) {
        let mut events = Vec::new();
        let mut asked = 0;
        let owner = request.session_id.clone().unwrap_or_default();
        let reply = reply_streaming_in(
            generator,
            &local_providers(),
            sessions,
            None,
            request,
            &mut |event| {
                if let TerminalAssistEventDto::Approval { approval } = &event {
                    on_approval(approval);
                    let decision = answers.get(asked).or(answers.last()).copied().unwrap_or(NO);
                    asked += 1;
                    assert!(approvals().decide(
                        &approval.id,
                        &ApprovalOwner::new(owner.as_str()),
                        decision
                    ));
                }
                events.push(event);
            },
        )
        .await
        .unwrap();
        (reply, events)
    }

    fn approvals_in(events: &[TerminalAssistEventDto]) -> Vec<&fm_transport_dto::FileApprovalDto> {
        events
            .iter()
            .filter_map(|event| match event {
                TerminalAssistEventDto::Approval { approval } => Some(approval),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn nothing_is_written_before_the_person_approves() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, "Understood."]);
        let sessions = Sessions::default();
        let (reply, events) = {
            let folder = dir.path().to_owned();
            answering_with(
                &fake,
                &sessions,
                writing_request("t", "summarise", dir.path()),
                &[NO],
                &mut |_| {
                    assert!(std::fs::read_dir(&folder).unwrap().next().is_none());
                },
            )
            .await
        };
        let asked = approvals_in(&events);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].kind, fm_transport_dto::FileApprovalKindDto::Create);
        assert_eq!(asked[0].path, "a.md");
        assert_eq!(reply.text, "Understood.");
        assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
        assert!(sessions.render("t").contains("declined to create files"));
    }

    #[tokio::test]
    async fn auto_approve_creates_files_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, "Done."]);
        let sessions = Sessions::default();
        let request = TerminalAssistRequestDto {
            auto_approve: true,
            permission_mode: None,
            ..writing_request("t", "summarise", dir.path())
        };
        let (reply, events) = ask_answering(&fake, &sessions, request, &[]).await;
        assert!(approvals_in(&events).is_empty());
        assert_eq!(reply.text, "Done.");
        assert!(dir.path().join("a.md").exists());
    }

    #[tokio::test]
    async fn plan_mode_refuses_file_writes_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, "I would create a.md."]);
        let sessions = Sessions::default();
        let request = TerminalAssistRequestDto {
            permission_mode: Some(fm_transport_dto::AgentPermissionModeDto::Plan),
            ..writing_request("t", "summarise", dir.path())
        };
        let (reply, events) = ask_answering(&fake, &sessions, request, &[YES]).await;
        assert!(approvals_in(&events).is_empty());
        assert_eq!(reply.text, "I would create a.md.");
        assert!(!dir.path().join("a.md").exists());
        assert!(sessions.render("t").contains("plan mode is read-only"));
        assert!(
            reply
                .steps
                .iter()
                .any(|step| step == "Not allowed: write_file")
        );
    }

    #[tokio::test]
    async fn accept_edits_mode_writes_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, "Done."]);
        let sessions = Sessions::default();
        let request = TerminalAssistRequestDto {
            permission_mode: Some(fm_transport_dto::AgentPermissionModeDto::AcceptEdits),
            ..writing_request("t", "summarise", dir.path())
        };
        let (reply, events) = ask_answering(&fake, &sessions, request, &[]).await;
        assert!(approvals_in(&events).is_empty());
        assert_eq!(reply.text, "Done.");
        assert!(dir.path().join("a.md").exists());
    }

    /// Asks with the person's permission rules, answering each approval with `answer`.
    async fn ask_with_rules(
        dir: &std::path::Path,
        replies: &[&str],
        rules: Vec<fm_settings::AgentPermissionRule>,
        answer: FileApprovalDecisionDto,
    ) -> (Sessions, Vec<TerminalAssistEventDto>) {
        let permissions = fm_settings::AgentPermissionSettings {
            default_mode: fm_settings::AgentPermissionMode::Ask,
            rules,
            allow_commands: false,
            ..Default::default()
        };
        ask_with(dir, replies, permissions, answer).await
    }

    /// Asks with the person's permission settings, answering each approval with `answer`.
    async fn ask_with(
        dir: &std::path::Path,
        replies: &[&str],
        permissions: fm_settings::AgentPermissionSettings,
        answer: FileApprovalDecisionDto,
    ) -> (Sessions, Vec<TerminalAssistEventDto>) {
        let fake = scripted(replies);
        let sessions = Sessions::default();
        let providers = local_providers();
        let terminal = TerminalHost {
            permissions,
            ..host(&providers, &sessions, None)
        };
        let mut events = Vec::new();
        super::reply_streaming(
            &fake,
            &terminal,
            ask_request("t", "look", dir),
            &mut |event| {
                if let TerminalAssistEventDto::Approval { approval } = &event {
                    assert!(approvals().decide(&approval.id, &ApprovalOwner::new("t"), answer));
                }
                events.push(event);
            },
        )
        .await
        .unwrap();
        (sessions, events)
    }

    fn rule(
        tool: &str,
        pattern: &str,
        permission: fm_settings::AgentPermission,
    ) -> fm_settings::AgentPermissionRule {
        fm_settings::AgentPermissionRule {
            tool: tool.to_owned(),
            pattern: Some(pattern.to_owned()),
            permission,
            learned: false,
        }
    }

    #[tokio::test]
    async fn a_deny_rule_keeps_a_file_from_being_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("private")).unwrap();
        std::fs::write(dir.path().join("private/diary.txt"), "hunter2").unwrap();
        let (sessions, events) = ask_with_rules(
            dir.path(),
            &[
                r#"TOOL {"tool":"read_file","path":"private/diary.txt"}"#,
                "Cannot.",
            ],
            vec![rule("*", "private/*", fm_settings::AgentPermission::Deny)],
            YES,
        )
        .await;
        assert!(approvals_in(&events).is_empty());
        let transcript = sessions.render("t");
        assert!(
            transcript.contains("read_file is not allowed"),
            "{transcript}"
        );
        assert!(!transcript.contains("hunter2"));
    }

    #[tokio::test]
    async fn an_ask_rule_shows_the_call_on_the_approval_card() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("plan.md"), "secret plan").unwrap();
        let replies = [r#"TOOL {"tool":"read_file","path":"plan.md"}"#, "Read."];
        let ask = vec![rule("read_file", "*.md", fm_settings::AgentPermission::Ask)];
        let (sessions, events) = ask_with_rules(dir.path(), &replies, ask.clone(), YES).await;
        let approvals = approvals_in(&events);
        assert_eq!(approvals.len(), 1);
        assert_eq!(approvals[0].path, "read_file");
        assert!(sessions.render("t").contains("secret plan"));
        let (sessions, _) = ask_with_rules(dir.path(), &replies, ask, NO).await;
        let transcript = sessions.render("t");
        assert!(
            transcript.contains("did not allow read_file"),
            "{transcript}"
        );
        assert!(!transcript.contains("secret plan"));
    }

    #[tokio::test]
    async fn multi_edit_changes_a_file_once_and_all_or_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.rs"), "fn one() {}\nfn two() {}\n").unwrap();
        let both = r#"TOOL {"tool":"multi_edit","path":"a.rs","edits":[{"old_text":"one","new_text":"uno"},{"old_text":"two","new_text":"dos"}]}"#;
        let fake = scripted(&[both, "Done."]);
        let sessions = Sessions::default();
        let (_, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "rename", dir.path()),
            &[YES],
        )
        .await;
        assert_eq!(approvals_in(&events).len(), 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.rs")).unwrap(),
            "fn uno() {}\nfn dos() {}\n"
        );

        let half = r#"TOOL {"tool":"multi_edit","path":"a.rs","edits":[{"old_text":"uno","new_text":"1"},{"old_text":"three","new_text":"3"}]}"#;
        let fake = scripted(&[half, "Stopped."]);
        let sessions = Sessions::default();
        let (_, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "rename", dir.path()),
            &[YES],
        )
        .await;
        assert!(approvals_in(&events).is_empty());
        assert!(sessions.render("t").contains("edit 2 of 2"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.rs")).unwrap(),
            "fn uno() {}\nfn dos() {}\n"
        );
    }

    #[tokio::test]
    async fn write_file_creates_folders_and_overwrites_only_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("old.txt"), "before\n").unwrap();
        let nested =
            r#"TOOL {"tool":"write_file","path":"src/util/mod.rs","content":"pub fn f() {}\n"}"#;
        let refused = r#"TOOL {"tool":"write_file","path":"old.txt","content":"after\n"}"#;
        let overwrite =
            r#"TOOL {"tool":"write_file","path":"old.txt","content":"after\n","overwrite":true}"#;
        let fake = scripted(&[nested, overwrite, "Done."]);
        let sessions = Sessions::default();
        let request = TerminalAssistRequestDto {
            permission_mode: Some(fm_transport_dto::AgentPermissionModeDto::AcceptEdits),
            ..writing_request("t", "set up", dir.path())
        };
        let (_, events) = ask_answering(&fake, &sessions, request.clone(), &[]).await;
        assert!(approvals_in(&events).is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("src/util/mod.rs")).unwrap(),
            "pub fn f() {}\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("old.txt")).unwrap(),
            "after\n"
        );
        assert!(
            sessions
                .render("t")
                .contains("Replaced the text of old.txt")
        );

        // Without overwrite an existing file the model named itself gets a numbered sibling.
        let fake = scripted(&[refused, "Done."]);
        let sessions = Sessions::default();
        ask_answering(&fake, &sessions, request, &[]).await;
        assert!(dir.path().join("old-2.txt").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("old.txt")).unwrap(),
            "after\n"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn write_file_refuses_a_folder_that_links_out_of_the_working_folder() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        let write = r#"TOOL {"tool":"write_file","path":"link/planted.md","content":"x"}"#;
        let fake = scripted(&[write, "Done."]);
        let sessions = Sessions::default();
        let request = TerminalAssistRequestDto {
            permission_mode: Some(fm_transport_dto::AgentPermissionModeDto::AcceptEdits),
            ..writing_request("t", "write", dir.path())
        };
        ask_answering(&fake, &sessions, request, &[]).await;
        assert!(!outside.path().join("planted.md").exists());
        assert!(sessions.render("t").contains("outside the working folder"));
    }

    #[tokio::test]
    async fn glob_finds_files_by_pattern_and_skips_ignored_ones() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src/deep")).unwrap();
        std::fs::create_dir_all(dir.path().join("build")).unwrap();
        std::fs::write(dir.path().join("src/a.rs"), "").unwrap();
        std::fs::write(dir.path().join("src/deep/b.rs"), "").unwrap();
        std::fs::write(dir.path().join("build/c.rs"), "").unwrap();
        std::fs::write(dir.path().join("src/readme.md"), "").unwrap();
        std::fs::write(dir.path().join(".gitignore"), "build/\n").unwrap();
        let fake = scripted(&[r#"TOOL {"tool":"glob","pattern":"**/*.rs"}"#, "Found."]);
        let sessions = Sessions::default();
        ask_answering(&fake, &sessions, ask_request("t", "find", dir.path()), &[]).await;
        let transcript = sessions.render("t");
        assert!(transcript.contains("src/a.rs"), "{transcript}");
        assert!(transcript.contains("src/deep/b.rs"), "{transcript}");
        assert!(!transcript.contains("build/c.rs"), "{transcript}");
        assert!(!transcript.contains("readme.md"), "{transcript}");
    }

    const EXEC_EXIT_7: &str =
        r#"TOOL {"tool":"exec","command":"exit 7","explanation":"Ends with code 7."}"#;

    fn commands_allowed(
        default_mode: fm_settings::AgentPermissionMode,
    ) -> fm_settings::AgentPermissionSettings {
        fm_settings::AgentPermissionSettings {
            default_mode,
            rules: Vec::new(),
            allow_commands: true,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn exec_asks_first_and_runs_once_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let replies = [EXEC_EXIT_7, "Ran."];
        let ask = commands_allowed(fm_settings::AgentPermissionMode::Ask);
        let (sessions, events) = ask_with(dir.path(), &replies, ask.clone(), YES).await;
        let approvals = approvals_in(&events);
        assert_eq!(approvals.len(), 1);
        assert_eq!(approvals[0].path, "exec");
        let transcript = sessions.render("t");
        assert!(transcript.contains("Exit code 7."), "{transcript}");

        let (sessions, _) = ask_with(dir.path(), &replies, ask, NO).await;
        let transcript = sessions.render("t");
        assert!(transcript.contains("did not allow exec"), "{transcript}");
        assert!(!transcript.contains("Exit code 7."));
    }

    #[derive(Default)]
    struct RuleSink(std::sync::Mutex<Vec<sendril_agent::PermissionRule>>);

    impl crate::agent::learned_rules::RuleSink for RuleSink {
        fn accept(&self, rule: &sendril_agent::PermissionRule) -> bool {
            self.0.lock().unwrap().push(rule.clone());
            true
        }
    }

    #[tokio::test]
    async fn the_fourth_approval_carries_a_rule_and_accepting_it_allows_the_rest() {
        const PWD: &str =
            r#"TOOL {"tool":"exec","command":"pwd","explanation":"Shows the folder."}"#;
        let dir = tempfile::tempdir().unwrap();
        let store_dir = tempfile::tempdir().unwrap();
        let store = crate::agent::learned_rules::LearnedRules::in_directory(store_dir.path());
        let sink = RuleSink::default();
        let more = |flag: &str| PWD.replace("\"pwd\"", &format!("\"pwd {flag}\""));
        let fake = scripted(&[
            PWD,
            &more("-L"),
            &more("-P"),
            &more("-L -P"),
            &more("-P -L"),
            "Done.",
        ]);
        let sessions = Sessions::default();
        let providers = local_providers();
        let terminal = TerminalHost {
            permissions: commands_allowed(fm_settings::AgentPermissionMode::Ask),
            learned: Some(crate::agent::learned_rules::LearningTooling {
                store: &store,
                sink: &sink,
                threshold: 3,
            }),
            ..host(&providers, &sessions, None)
        };
        let mut shown = Vec::new();
        super::reply_streaming(
            &fake,
            &terminal,
            ask_request("t", "look", dir.path()),
            &mut |event| {
                if let TerminalAssistEventDto::Approval { approval } = &event {
                    shown.push(approval.proposal.clone());
                    let decision = if approval.proposal.is_some() {
                        FileApprovalDecisionDto::AlwaysAllow
                    } else {
                        YES
                    };
                    assert!(approvals().decide(&approval.id, &ApprovalOwner::new("t"), decision));
                }
            },
        )
        .await
        .unwrap();
        // Three plain approvals, then the offer; the accepted rule covers the fifth call.
        assert_eq!(shown.len(), 4);
        assert!(shown[..3].iter().all(Option::is_none));
        let offered = shown[3].as_ref().unwrap();
        assert_eq!(offered.tool, "exec");
        assert_eq!(offered.pattern.as_deref(), Some("pwd*"));
        let accepted = sink.0.lock().unwrap();
        assert_eq!(accepted.len(), 1);
        assert_eq!(accepted[0].pattern.as_deref(), Some("pwd*"));
    }

    #[tokio::test]
    async fn dont_suggest_again_suppresses_the_rule_and_leaves_the_question_open() {
        const PWD: &str =
            r#"TOOL {"tool":"exec","command":"pwd","explanation":"Shows the folder."}"#;
        let dir = tempfile::tempdir().unwrap();
        let store_dir = tempfile::tempdir().unwrap();
        let store = crate::agent::learned_rules::LearnedRules::in_directory(store_dir.path());
        let sink = RuleSink::default();
        let more = |flag: &str| PWD.replace("\"pwd\"", &format!("\"pwd {flag}\""));
        let fake = scripted(&[
            PWD,
            &more("-L"),
            &more("-P"),
            &more("-L -P"),
            &more("-P -L"),
            "Done.",
        ]);
        let sessions = Sessions::default();
        let providers = local_providers();
        let terminal = TerminalHost {
            permissions: commands_allowed(fm_settings::AgentPermissionMode::Ask),
            learned: Some(crate::agent::learned_rules::LearningTooling {
                store: &store,
                sink: &sink,
                threshold: 3,
            }),
            ..host(&providers, &sessions, None)
        };
        let mut shown = Vec::new();
        let mut still_open = Vec::new();
        super::reply_streaming(
            &fake,
            &terminal,
            ask_request("t", "look", dir.path()),
            &mut |event| {
                if let TerminalAssistEventDto::Approval { approval } = &event {
                    shown.push(approval.proposal.clone());
                    let owner = ApprovalOwner::new("t");
                    if approval.proposal.is_some() {
                        // The action alone decides nothing: the question can still be answered.
                        assert!(approvals().decide(
                            &approval.id,
                            &owner,
                            FileApprovalDecisionDto::DontSuggest
                        ));
                        still_open.push(true);
                    }
                    assert!(approvals().decide(&approval.id, &owner, YES));
                }
            },
        )
        .await
        .unwrap();
        // Offered on the fourth call; the suppression keeps it off the fifth; no rule was added.
        assert_eq!(shown.len(), 5);
        assert!(shown[3].is_some());
        assert!(shown[4].is_none());
        assert_eq!(still_open, [true]);
        assert!(sink.0.lock().unwrap().is_empty());
    }

    /// Runs `commands` as `exec` calls in a terminal session that learns rules after one approval,
    /// answers every card "approve and always allow", and returns every card shown and the rules
    /// that were added.
    async fn always_allowing(
        commands: &[&str],
    ) -> (
        Vec<fm_transport_dto::FileApprovalDto>,
        Vec<sendril_agent::PermissionRule>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let store_dir = tempfile::tempdir().unwrap();
        let store = crate::agent::learned_rules::LearnedRules::in_directory(store_dir.path());
        let sink = RuleSink::default();
        let mut replies: Vec<String> = commands
            .iter()
            .map(|command| {
                format!(r#"TOOL {{"tool":"exec","command":"{command}","explanation":"Does it."}}"#)
            })
            .collect();
        replies.push("Done.".to_owned());
        let replies: Vec<&str> = replies.iter().map(String::as_str).collect();
        let fake = scripted(&replies);
        let sessions = Sessions::default();
        let providers = local_providers();
        let terminal = TerminalHost {
            permissions: commands_allowed(fm_settings::AgentPermissionMode::Ask),
            learned: Some(crate::agent::learned_rules::LearningTooling {
                store: &store,
                sink: &sink,
                threshold: 1,
            }),
            ..host(&providers, &sessions, None)
        };
        let mut shown = Vec::new();
        super::reply_streaming(
            &fake,
            &terminal,
            ask_request("t", "look", dir.path()),
            &mut |event| {
                if let TerminalAssistEventDto::Approval { approval } = &event {
                    shown.push(approval.clone());
                    let always = FileApprovalDecisionDto::AlwaysAllow;
                    assert!(approvals().decide(&approval.id, &ApprovalOwner::new("t"), always));
                }
            },
        )
        .await
        .unwrap();
        let rules = sink.0.lock().unwrap().clone();
        (shown, rules)
    }

    /// Task 0429: a command that deletes or writes outside the working folder is never offered as
    /// a rule, and answering "always allow" anyway adds none, however often it was approved. The
    /// commands are harmless where they run: they name files that do not exist.
    #[tokio::test]
    async fn a_deleting_or_outside_writing_command_gets_no_proposal_and_no_rule() {
        let (shown, rules) = always_allowing(&[
            "rm -f gone-1.txt",
            "rm -f gone-2.txt",
            "cp missing-1.txt ../copy-1.txt",
            "cp missing-2.txt ../copy-2.txt",
            "find . -name gone-3.txt -delete",
        ])
        .await;
        assert_eq!(shown.len(), 5);
        assert!(
            shown.iter().all(|card| card.proposal.is_none()),
            "{shown:?}"
        );
        assert!(rules.is_empty(), "{rules:?}");
        // Every card carries the backend's reading of the command, not only the model's words.
        let effects = |index: usize| &shown[index].command.as_ref().unwrap().effects;
        assert_eq!(effects(0).deletes, ["gone-1.txt"]);
        assert_eq!(effects(2).writes, ["../copy-1.txt"]);
        assert_eq!(effects(4).deletes, ["."]);
        assert!(
            shown
                .iter()
                .all(|card| !card.command.as_ref().unwrap().read_only)
        );
    }

    /// The same session still learns a harmless command, so the refusal above is the classifier's
    /// doing and not a broken learning loop.
    #[tokio::test]
    async fn a_harmless_command_in_the_same_session_is_still_offered() {
        let (shown, rules) = always_allowing(&["pwd", "pwd -L", "pwd -P"]).await;
        assert!(shown[0].proposal.is_none());
        assert_eq!(
            shown[1].proposal.as_ref().unwrap().pattern.as_deref(),
            Some("pwd*")
        );
        assert_eq!(rules.len(), 1);
        assert_eq!(shown.len(), 2, "the accepted rule covers the third call");
    }

    #[tokio::test]
    async fn exec_is_not_offered_unless_turned_on_and_plan_mode_refuses_it() {
        let dir = tempfile::tempdir().unwrap();
        let replies = [EXEC_EXIT_7, "Ok."];
        let (sessions, events) = ask_with_rules(dir.path(), &replies, Vec::new(), YES).await;
        assert!(approvals_in(&events).is_empty());
        assert!(!sessions.render("t").contains("Exit code 7."));

        let plan = commands_allowed(fm_settings::AgentPermissionMode::Plan);
        let (sessions, events) = ask_with(dir.path(), &replies, plan, YES).await;
        assert!(approvals_in(&events).is_empty());
        let transcript = sessions.render("t");
        assert!(
            transcript.contains("plan mode is read-only"),
            "{transcript}"
        );
    }

    #[tokio::test]
    async fn auto_mode_runs_exec_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let auto = commands_allowed(fm_settings::AgentPermissionMode::Auto);
        let (sessions, events) = ask_with(dir.path(), &[EXEC_EXIT_7, "Ran."], auto, YES).await;
        assert!(approvals_in(&events).is_empty());
        assert!(sessions.render("t").contains("Exit code 7."));
    }

    #[tokio::test]
    async fn one_approval_covers_the_later_files_of_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, WRITE_B, "Done."]);
        let sessions = Sessions::default();
        let (reply, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "summarise", dir.path()),
            &[YES],
        )
        .await;
        assert_eq!(approvals_in(&events).len(), 1);
        assert_eq!(reply.text, "Done.");
        assert_eq!(
            reply.steps,
            vec!["Created ./a.md (3 B)", "Created ./b.md (3 B)"]
        );
        assert!(dir.path().join("a.md").exists());
        assert!(dir.path().join("b.md").exists());
    }

    #[tokio::test]
    async fn a_question_grant_ends_with_the_question_but_a_session_grant_stays() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, "ok", WRITE_B, "ok"]);
        let sessions = Sessions::default();
        ask_answering(
            &fake,
            &sessions,
            writing_request("t", "one", dir.path()),
            &[YES],
        )
        .await;
        let (_, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "two", dir.path()),
            &[NO],
        )
        .await;
        assert_eq!(
            approvals_in(&events).len(),
            1,
            "asked again for the next question"
        );

        let fake = scripted(&[WRITE_A, "ok", WRITE_B, "ok"]);
        let sessions = Sessions::default();
        let session = FileApprovalDecisionDto::ThisSession;
        ask_answering(
            &fake,
            &sessions,
            writing_request("s", "one", dir.path()),
            &[session],
        )
        .await;
        let (_, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("s", "two", dir.path()),
            &[NO],
        )
        .await;
        assert!(approvals_in(&events).is_empty());
        assert!(dir.path().join("b.md").exists());
    }

    #[tokio::test]
    async fn explicitly_requested_summary_is_created_in_cwd_and_can_be_prepended() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("source files");
        std::fs::create_dir(&sub).unwrap();
        let root = url::Url::from_directory_path(dir.path())
            .unwrap()
            .to_string();
        let sessions = Sessions::default();
        let fake = scripted(&[
            r##"TOOL {"tool":"write_file","path":"./summaries.md","content":"# Summary"}"##,
            "Done.",
        ]);
        let request = TerminalAssistRequestDto {
            root: Some(root.clone()),
            ..writing_request(
                "t",
                "Summarise each file in this folder and write all summaries to summaries.md.",
                &sub,
            )
        };
        let (_, events) = ask_answering(&fake, &sessions, request, &[]).await;
        assert!(approvals_in(&events).is_empty());
        let destination = sub.join("summaries.md");
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "# Summary");
        assert!(
            sessions
                .render("t")
                .contains("Created source files/summaries.md")
        );
        assert!(!sub.join("summaries").exists());

        let fake = scripted(&[
            r##"TOOL {"tool":"edit_file","path":"source files/summaries.md","prepend":true,"new_text":"# Table\n\n"}"##,
            "Updated.",
        ]);
        let request = TerminalAssistRequestDto {
            root: Some(root),
            ..writing_request("t", "Include a table at the start of the same file.", &sub)
        };
        let (_, events) = ask_answering(&fake, &sessions, request, &[YES]).await;
        let asked = approvals_in(&events);
        assert_eq!(asked.len(), 1);
        assert!(asked[0].diff.contains("+# Table"));
        assert_eq!(
            std::fs::read_to_string(destination).unwrap(),
            "# Table\n\n# Summary"
        );
    }

    const EDIT_NOTES: &str = r##"TOOL {"tool":"edit_file","path":"notes.md","old_text":"Old line.","new_text":"New line."}"##;

    #[tokio::test]
    async fn an_edit_shows_its_diff_and_writes_only_after_approval() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.md");
        std::fs::write(&file, "# Notes\nOld line.\nEnd.\n").unwrap();
        let fake = scripted(&[EDIT_NOTES, "Done."]);
        let sessions = Sessions::default();
        let (reply, events) = {
            let file = file.clone();
            answering_with(
                &fake,
                &sessions,
                writing_request("t", "fix it", dir.path()),
                &[YES],
                &mut |_| {
                    assert_eq!(
                        std::fs::read_to_string(&file).unwrap(),
                        "# Notes\nOld line.\nEnd.\n"
                    );
                },
            )
            .await
        };
        let asked = approvals_in(&events);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].path, "notes.md");
        assert_eq!(asked[0].kind, fm_transport_dto::FileApprovalKindDto::Edit);
        assert_eq!((asked[0].added, asked[0].removed), (1, 1));
        assert!(
            asked[0].diff.contains("-Old line.\n+New line.\n"),
            "{}",
            asked[0].diff
        );
        assert_eq!(reply.text, "Done.");
        assert_eq!(reply.steps, vec!["Edited notes.md (+1 −1)"]);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "# Notes\nNew line.\nEnd.\n"
        );
    }

    #[tokio::test]
    async fn an_approved_edit_reports_its_diff_to_the_person_not_the_model() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "# Notes\nOld line.\nEnd.\n").unwrap();
        let fake = scripted(&[EDIT_NOTES, "Done."]);
        let sessions = Sessions::default();
        let (_, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "fix it", dir.path()),
            &[YES],
        )
        .await;
        let changed: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                TerminalAssistEventDto::FileChanged {
                    path,
                    diff,
                    created,
                    ..
                } => Some((path.as_str(), diff.as_str(), *created)),
                _ => None,
            })
            .collect();
        assert_eq!(changed.len(), 1, "{events:?}");
        assert_eq!((changed[0].0, changed[0].2), ("notes.md", false));
        assert!(changed[0].1.contains("-Old line.\n+New line.\n"));
        let conversation = format!("{:?}", sessions.messages("t"));
        assert!(!conversation.contains("+New line."), "{conversation}");
    }

    #[tokio::test]
    async fn a_file_changed_after_the_proposal_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.md");
        std::fs::write(&file, "Old line.\n").unwrap();
        let fake = scripted(&[EDIT_NOTES, "Ok."]);
        let sessions = Sessions::default();
        let someone_else = file.clone();
        answering_with(
            &fake,
            &sessions,
            writing_request("t", "fix it", dir.path()),
            &[YES],
            &mut |_| {
                std::fs::write(&someone_else, "Old line.\nSomeone else wrote this.\n").unwrap();
            },
        )
        .await;
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "Old line.\nSomeone else wrote this.\n"
        );
        assert!(
            sessions
                .render("t")
                .contains("changed after the edit was proposed")
        );
    }

    #[tokio::test]
    async fn a_declined_edit_leaves_the_file_and_tells_the_model_to_stop() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.md");
        std::fs::write(&file, "Old line.\n").unwrap();
        let fake = scripted(&[EDIT_NOTES, "Understood."]);
        let sessions = Sessions::default();
        let (reply, _) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "fix it", dir.path()),
            &[NO],
        )
        .await;
        assert_eq!(reply.text, "Understood.");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Old line.\n");
        assert!(
            sessions
                .render("t")
                .contains("declined the edit to notes.md")
        );
    }

    #[tokio::test]
    async fn auto_approve_edits_without_asking_and_errors_reach_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.md");
        std::fs::write(&file, "Old line.\n").unwrap();
        std::fs::write(dir.path().join(".env"), "TOKEN=x\n").unwrap();
        let secret = r##"TOOL {"tool":"edit_file","path":".env","old_text":"x","new_text":"y"}"##;
        let missing =
            r##"TOOL {"tool":"edit_file","path":"notes.md","old_text":"Absent","new_text":"y"}"##;
        let fake = scripted(&[EDIT_NOTES, secret, missing, "Done."]);
        let sessions = Sessions::default();
        let request = TerminalAssistRequestDto {
            auto_approve: true,
            permission_mode: None,
            ..writing_request("t", "fix it", dir.path())
        };
        let (reply, events) = ask_answering(&fake, &sessions, request, &[]).await;
        assert!(approvals_in(&events).is_empty());
        assert_eq!(reply.text, "Done.");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "New line.\n");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(".env")).unwrap(),
            "TOKEN=x\n"
        );
        let conversation = sessions.render_within("t", 64 * 1024);
        assert!(conversation.contains("may hold secrets"), "{conversation}");
        assert!(conversation.contains("was not found"), "{conversation}");
    }

    #[tokio::test]
    async fn several_edits_in_one_reply_cost_one_round_trip_and_one_question() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "one\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "one\n").unwrap();
        let both = format!(
            "{}\n{}",
            r##"TOOL {"tool":"edit_file","path":"a.md","old_text":"one","new_text":"two"}"##,
            r##"TOOL {"tool":"edit_file","path":"b.md","old_text":"one","new_text":"two"}"##,
        );
        let fake = scripted(&[both.as_str(), "Both done."]);
        let sessions = Sessions::default();
        let (reply, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "change both", dir.path()),
            &[YES],
        )
        .await;
        assert_eq!(reply.text, "Both done.");
        assert_eq!(
            approvals_in(&events).len(),
            1,
            "the grant covers the second edit"
        );
        assert_eq!(
            fake.seen.lock().unwrap().len(),
            2,
            "one reply with the edits, one answer"
        );
        for name in ["a.md", "b.md"] {
            assert_eq!(
                std::fs::read_to_string(dir.path().join(name)).unwrap(),
                "two\n"
            );
        }
    }

    #[tokio::test]
    async fn declining_one_change_declines_the_ones_queued_behind_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "one\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "one\n").unwrap();
        let both = format!(
            "{}\n{}",
            r##"TOOL {"tool":"edit_file","path":"a.md","old_text":"one","new_text":"two"}"##,
            r##"TOOL {"tool":"edit_file","path":"b.md","old_text":"one","new_text":"two"}"##,
        );
        let fake = scripted(&[both.as_str(), "Understood."]);
        let sessions = Sessions::default();
        let (_, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "change both", dir.path()),
            &[NO],
        )
        .await;
        assert_eq!(
            approvals_in(&events).len(),
            1,
            "the second one is not asked"
        );
        for name in ["a.md", "b.md"] {
            assert_eq!(
                std::fs::read_to_string(dir.path().join(name)).unwrap(),
                "one\n"
            );
        }
    }

    #[tokio::test]
    async fn stopping_the_request_declines_what_waits_for_an_answer() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, "Stopped."]);
        let sessions = Sessions::default();
        let mut events = Vec::new();
        reply_streaming_in(
            &fake,
            &local_providers(),
            &sessions,
            None,
            writing_request("t", "go", dir.path()),
            &mut |event| {
                if matches!(event, TerminalAssistEventDto::Approval { .. }) {
                    // The person pressed ESC instead of answering.
                    sessions.cancel("t");
                    approvals().decline_owner(&ApprovalOwner::new("t"));
                }
                events.push(event);
            },
        )
        .await
        .unwrap();
        assert!(!dir.path().join("a.md").exists());
    }

    #[tokio::test]
    async fn declining_writes_nothing_and_tells_the_model_to_stop() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, "Ok."]);
        let sessions = Sessions::default();
        let (reply, _) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "go", dir.path()),
            &[NO],
        )
        .await;
        assert_eq!(reply.text, "Ok.");
        assert!(!dir.path().join("a.md").exists());
        assert!(sessions.render("t").contains("declined to create files"));
    }

    #[tokio::test]
    async fn a_bad_name_is_refused_to_the_model_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[
            r#"TOOL {"tool":"write_file","path":"../../.zshrc","content":"x"}"#,
            "Cannot.",
        ]);
        let sessions = Sessions::default();
        let (reply, events) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "go", dir.path()),
            &[],
        )
        .await;
        assert!(approvals_in(&events).is_empty());
        assert_eq!(reply.text, "Cannot.");
        assert!(sessions.render("t").contains("outside the working folder"));
    }

    #[tokio::test]
    async fn the_tool_is_unavailable_when_the_setting_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&[WRITE_A, "No files."]);
        let sessions = Sessions::default();
        ask_local(&fake, &sessions, ask_request("t", "go", dir.path())).await;
        assert!(sessions.render("t").contains("turned off"));
        let off = agent_tools::registry(false);
        let on = agent_tools::registry(true);
        assert!(!off.prompt_for(ToolCalling::Text).contains("write_file"));
        assert!(on.prompt_for(ToolCalling::Text).contains("write_file"));
    }

    #[tokio::test]
    async fn the_file_count_per_question_is_limited() {
        let dir = tempfile::tempdir().unwrap();
        // Eight calls fit in a reply, and the turn has a step limit.
        let calls: Vec<String> = std::iter::once(WRITE_A.to_owned())
            .chain(
                (0..crate::agent::agent_host::MAX_FILES_PER_QUESTION).map(|index| {
                    format!(r#"TOOL {{"tool":"write_file","path":"f{index}.md","content":"x"}}"#)
                }),
            )
            .collect();
        let mut script: Vec<&str> = Vec::new();
        let replies: Vec<String> = calls.chunks(8).map(|chunk| chunk.join("\n")).collect();
        script.extend(replies.iter().map(String::as_str));
        script.push("Stopped.");
        let fake = scripted(&script);
        let sessions = Sessions::default();
        let (reply, _) = ask_answering(
            &fake,
            &sessions,
            writing_request("t", "go", dir.path()),
            &[YES],
        )
        .await;
        assert_eq!(reply.text, "Stopped.");
        let created = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(created, crate::agent::agent_host::MAX_FILES_PER_QUESTION);
        assert!(sessions.render("t").contains("limit for this question"));
    }

    // --- skills and notes as skills (task 0339) ---

    struct SkillNotes;

    #[async_trait]
    impl NotesAccess for SkillNotes {
        async fn run(&self, call: NoteToolCall) -> ToolOutcome<NoteProposal> {
            match call {
                NoteToolCall::Read { path } => ToolOutcome::output(
                    format!("Read note {path}"),
                    format!("Note {path}:\n1. certbot renew"),
                ),
                _ => ToolOutcome::output("Notes", "unused"),
            }
        }

        async fn skills(&self, _query: &str) -> Vec<sendril_agent::NoteSkill> {
            vec![sendril_agent::NoteSkill {
                name: "nginx-cert".to_owned(),
                description: "Use when replacing a certificate".to_owned(),
                path: "ops/nginx.md".to_owned(),
            }]
        }
    }

    fn project_skill(dir: &std::path::Path) {
        let skill = dir.join(".claude/skills/release");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(
            skill.join("SKILL.md"),
            "---\nname: release\ndescription: Use when cutting a release\n---\nTag, then push.\n",
        )
        .unwrap();
        std::fs::write(skill.join("checklist.md"), "- changelog").unwrap();
    }

    #[tokio::test]
    async fn skills_and_matching_notes_are_in_the_prompt_and_load_on_demand() {
        let dir = tempfile::tempdir().unwrap();
        project_skill(dir.path());
        let fake = scripted(&[
            r#"TOOL {"tool":"read_skill","name":"release"}"#,
            r#"TOOL {"tool":"read_skill_file","name":"release","path":"checklist.md"}"#,
            r#"TOOL {"tool":"read_skill","name":"nginx-cert"}"#,
            "Done.",
        ]);
        let sessions = Sessions::default();
        let reply = reply_in(
            &fake,
            &ProviderRegistry::new(),
            &sessions,
            Some(&SkillNotes),
            ask_request("t", "cut a release and renew the certificate", dir.path()),
        )
        .await
        .unwrap();

        assert_eq!(reply.text, "Done.");
        assert_eq!(
            reply.steps,
            [
                "Loaded skill release",
                "Read checklist.md in skill release",
                "Loaded skill nginx-cert"
            ]
        );
        let prompt = &fake.seen.lock().unwrap()[0].1.system_prompt;
        assert!(prompt.contains("- read_skill: Loads a skill"));
        assert!(prompt.contains("- release: Use when cutting a release [project]"));
        assert!(prompt.contains("- nginx-cert: Use when replacing a certificate [note]"));
        let transcript = sessions.render("t");
        assert!(transcript.contains("Tag, then push."));
        assert!(transcript.contains("- changelog"));
        assert!(transcript.contains("1. certbot renew"));
    }

    #[tokio::test]
    async fn a_skill_script_is_never_run_and_bad_skill_arguments_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        project_skill(dir.path());
        let fake = scripted(&[
            r#"TOOL {"tool":"read_skill","name":"release","extra":1}"#,
            r#"TOOL {"tool":"read_skill_file","name":"release","path":"../../../etc/hosts"}"#,
            r#"TOOL {"tool":"read_skill"}"#,
            "Stopped.",
        ]);
        let sessions = Sessions::default();
        let reply = ask_in(&fake, &sessions, ask_request("t", "release", dir.path()))
            .await
            .unwrap();
        assert_eq!(reply.text, "Stopped.");
        assert!(reply.run_command.is_none());
        let transcript = sessions.render("t");
        assert!(transcript.contains("is not available."));
        assert!(transcript.contains("Error: invalid arguments for read_skill"));
    }

    #[tokio::test]
    async fn a_native_endpoint_gets_the_tools_as_a_list_not_in_the_prompt() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        let mut fake = scripted(&[
            r#"TOOL {"tool":"read_file","path":"a.txt"}"#,
            "It says alpha.",
        ]);
        fake.native = true;
        let sessions = Sessions::default();

        let reply = ask_local(
            &fake,
            &sessions,
            ask_request("t", "what is in a.txt?", dir.path()),
        )
        .await;

        assert_eq!(reply.text, "It says alpha.");
        assert_eq!(reply.steps, ["Read a.txt"]);
        let seen = fake.seen.lock().unwrap();
        let names: Vec<&str> = seen[0]
            .1
            .tools
            .iter()
            .map(|tool| tool.name.as_ref())
            .collect();
        assert!(names.contains(&"read_file") && names.contains(&"run_command"));
        assert!(!names.contains(&"write_file"));
        assert!(
            seen[0]
                .1
                .tools
                .iter()
                .all(|tool| tool.schema["type"] == "object")
        );
        let prompt = &seen[0].1.system_prompt;
        assert!(prompt.starts_with(ASK_INTRO));
        assert!(!prompt.contains("TOOL {json}"));
        assert!(!prompt.contains("- read_file"));
    }

    #[tokio::test]
    async fn a_text_protocol_endpoint_gets_no_tools_list() {
        let dir = tempfile::tempdir().unwrap();
        let fake = scripted(&["Hello."]);
        let sessions = Sessions::default();
        ask_local(&fake, &sessions, ask_request("t", "hi", dir.path())).await;
        let seen = fake.seen.lock().unwrap();
        assert!(seen[0].1.tools.is_empty());
        assert!(seen[0].1.system_prompt.contains("TOOL {json}"));
        assert!(seen[0].1.system_prompt.contains("- read_file"));
    }
}
