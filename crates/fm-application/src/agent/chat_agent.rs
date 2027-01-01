//! The chat with tools (tasks 0339, 0371): the same agent loop as the terminal assistant. The model
//! may list, read and search the folder the person chose, look through their notes and skills, and
//! propose a note for review. When the person allows it, it may also create and edit files in that
//! folder, each change after their approval, exactly as in the terminal. It cannot run commands
//! or leave the folder. Whatever it reads goes to the chat endpoint under the consent that already
//! covers the conversation: a cloud endpoint without consent fails before anything is sent.

use std::sync::Arc;

use fm_transport_dto::{ChatFailureDto, ChatReplyEventDto, NoteProposalDto};
use fm_vfs::ProviderRegistry;
use sendril_agent::text::truncate_to_bytes;
use sendril_agent::{
    Dialect, Message, NotesAccess, Reasoning, SkillIndex, ToolCallRecord, ToolCalling, ToolSpec,
    fit_messages,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::agent::agent_host::{
    AgentSession, AgentTooling, AgentTurnHost, ApprovalBroker, ApprovalOwner, ConversationGrants,
    ConversationLedger, ConversationStore, GrantAccess, NamedHost, ProcessTable, RunScope,
    SessionSetup, SkillScope, StablePrefix, StepLog, TurnOutcome, TurnSettings, TurnSink,
    approval_dto, line_counts, note_proposal_dto, request_policy,
};
use crate::agent::chat_generator::ChatGenerator;
use sendril_llm::{LlmImageAttachment, ThinkingRequest};

/// Most bytes of tool exchanges kept while tools run; the oldest exchanges drop out first. The
/// conversation itself (with the person's question) is bounded by the chat and always kept.
const MAX_EXCHANGE_BYTES: usize = 192 * 1024;
/// Longest tool result added to the transcript, in bytes.
const MAX_TOOL_BYTES: usize = 16 * 1024;
/// Longest step line kept with a reply, in bytes.
const MAX_STEP_BYTES: usize = 200;
/// Most bytes of tool exchanges saved with a reply (task 0359); the oldest drop out first.
const MAX_SAVED_EXCHANGE_BYTES: usize = 24 * 1024;

const TOOLS_INTRO: &str = "\nYou can look things up in the folder the person chose, in their \
     notes and in the skills listed below. Paths are relative to that folder and cannot leave it. \
     Use these tools only when the question needs something from those places; answer general \
     questions from your own knowledge, and do not mention the tools then. When you do look \
     something up, make the call in the same reply rather than saying you will.";

/// What the chat tells the model when it may not run commands.
const NO_COMMANDS_INTRO: &str = " You cannot run commands.";

/// What the chat tells the model about changing files, when the person allowed it.
const FILE_CHANGES_INTRO: &str = "\nYou can create files with write_file (subfolders allowed) and \
     change existing files with edit_file or multi_edit, in the folder the person chose. The person approves each change, and may \
     decline it; if they do, stop and wait for their next message.";

/// What the chat tells the model when it may not change files.
const NO_FILE_CHANGES_INTRO: &str = " You cannot change files.";

/// What the chat needs from the application to run tools.
pub(crate) struct ChatTooling<'a> {
    /// The providers the folder is opened through.
    pub(crate) providers: &'a ProviderRegistry,
    /// The notes folder, when one is set.
    pub(crate) notes: Option<&'a dyn NotesAccess>,
    /// Which skill folders may be read.
    pub(crate) skill_scope: SkillScope,
    /// The skill headers remembered between requests.
    pub(crate) skills: &'a Arc<SkillIndex>,
    /// The file changes waiting for the person's answer (task 0371).
    pub(crate) approvals: &'a ApprovalBroker,
    /// What the person allowed for the file changes of each conversation.
    pub(crate) grants: &'a ConversationGrants,
    /// The tools of the running MCP servers (task 0370).
    pub(crate) sources: &'a sendril_agent::SourceRegistry,
    /// Source tools above which they are searched instead of listed (task 0470).
    pub(crate) tool_search_threshold: u32,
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

impl<'a> ChatTooling<'a> {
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

/// Why a chat turn stopped for the person.
pub(crate) enum ChatInterrupt {
    /// A note to review.
    Note(sendril_agent::NoteProposal),
    /// A question (`ask_person`, task 0472), shown as the reply.
    Question(sendril_agent::Question),
}

impl From<sendril_agent::NoteProposal> for ChatInterrupt {
    fn from(proposal: sendril_agent::NoteProposal) -> Self {
        Self::Note(proposal)
    }
}

impl From<sendril_agent::Question> for ChatInterrupt {
    fn from(question: sendril_agent::Question) -> Self {
        Self::Question(question)
    }
}

/// How a chat turn with tools ended.
pub(crate) enum AgentEnd {
    /// The model answered.
    Answer(String),
    /// The model asked a question (`ask_person`, task 0472); the answer is the next message.
    Question(sendril_agent::Question),
    /// The model drafted a note for the person to review.
    Proposal(NoteProposalDto),
}

/// A finished chat turn with tools.
pub(crate) struct AgentReply {
    pub(crate) end: AgentEnd,
    /// The step lines shown while it ran.
    pub(crate) steps: Vec<String>,
    /// The model's calls and their (redacted, bounded) results, without the final answer, to be
    /// saved with the reply so a later question still has them (task 0359).
    pub(crate) exchanges: Vec<Message>,
}

/// Everything one turn with tools needs besides the model.
pub(crate) struct AgentRun<'a> {
    pub(crate) system_prompt: &'a str,
    pub(crate) folder: &'a str,
    pub(crate) question: &'a str,
    pub(crate) transcript: String,
    pub(crate) images: Vec<LlmImageAttachment>,
    /// Whether `web_fetch` may read public web pages (task 0363).
    pub(crate) allow_web: bool,
    /// Whether the model may create and edit files in `folder`, each after approval (task 0371).
    pub(crate) allow_file_writes: bool,
    /// Whether the changes are written without asking (the chat's auto-approve switch).
    pub(crate) auto_approve: bool,
    /// The conversation's permission mode (task 0391), when it chose one.
    pub(crate) permission_mode: Option<fm_transport_dto::AgentPermissionModeDto>,
    /// The conversation, which keeps what the person allowed for the rest of the conversation.
    pub(crate) conversation: Uuid,
    /// The request, which owns the approvals it waits for until it ends or is stopped.
    pub(crate) owner: ApprovalOwner,
    /// Local hosts the person named in messages they typed, which `web_fetch` may read (0365).
    pub(crate) named_hosts: Vec<NamedHost>,
    /// The conversation's thinking effort (task 0361).
    pub(crate) thinking: ThinkingRequest,
    pub(crate) cancellation: &'a CancellationToken,
}

/// Runs one chat turn with the read-only tools.
pub(crate) async fn run(
    generator: &impl ChatGenerator,
    tooling: &ChatTooling<'_>,
    input: AgentRun<'_>,
    on_event: &mut (dyn FnMut(ChatReplyEventDto) + Send),
) -> Result<AgentReply, ChatFailureDto> {
    // The changing tools are always understood; the prompt describes them only when allowed.
    let policy = request_policy(
        &tooling.permissions,
        input.permission_mode,
        input.auto_approve,
    );
    let process_owner = input.conversation.to_string();
    let mut session = AgentSession::open(
        generator,
        tooling.agent(),
        &[&sendril_agent::AskPersonPack],
        SessionSetup {
            folder: input.folder,
            question: input.question,
            skill_scope: tooling.skill_scope,
            allow_web: input.allow_web,
            allow_commands: tooling.permissions.allow_commands,
            run_code: tooling.permissions.run_code,
            web_search_url: &tooling.permissions.web_search_url,
            tool_search_threshold: tooling.tool_search_threshold,
            allow_file_changes: input.allow_file_writes,
            plan_mode: policy.mode == sendril_agent::PermissionMode::Plan,
            board_key: &process_owner,
        },
    )
    .await;
    let intro = format!(
        "{}{TOOLS_INTRO}{}{}",
        input.system_prompt,
        if tooling.permissions.allow_commands {
            ""
        } else {
            NO_COMMANDS_INTRO
        },
        if input.allow_file_writes {
            FILE_CHANGES_INTRO
        } else {
            NO_FILE_CHANGES_INTRO
        }
    );
    let mut turn = chat_turn(
        generator,
        session.system_prompt(&intro),
        input.transcript,
        (session.calling(), session.tool_specs()),
        input.cancellation,
    );
    turn.settings_mut().dialect = session.dialect();
    turn.settings_mut().images = input.images;
    turn.settings_mut().thinking = input.thinking;
    let grants = tooling.grants.of(input.conversation);
    // A new question starts with fresh limits; only a conversation-wide grant survives.
    grants.with(&mut |grants| grants.new_question());
    let mut log = StepLog::new(Some(MAX_STEP_BYTES));
    session.announce_source_notes(&mut log, &mut ChatSink(&mut *on_event));
    let scope = RunScope {
        working_directory: None,
        question: input.question,
        allow_file_writes: input.allow_file_writes,
        policy,
        named_hosts: input.named_hosts,
        owner: &input.owner,
        process_owner: &process_owner,
        grants: &grants,
        cancellation: input.cancellation.clone(),
        stopped: None,
    };
    let outcome = session
        .run_reporting(
            generator,
            &mut turn,
            scope,
            &mut log,
            &mut ChatSink(&mut *on_event),
        )
        .await;
    // Only an answer or a question is kept in the conversation; what any other turn was told of
    // its background processes would be lost with it (task 0572).
    if !matches!(
        outcome,
        Ok(TurnOutcome::Answered(_) | TurnOutcome::Interrupted { .. })
    ) {
        tooling.processes.forget_turn(&process_owner);
    }
    let end = match outcome? {
        TurnOutcome::Answered(text) => AgentEnd::Answer(text),
        TurnOutcome::Empty => return Err(ChatFailureDto::Empty),
        TurnOutcome::CutOff => return Err(ChatFailureDto::ReplyCutOff),
        TurnOutcome::Cancelled => return Err(ChatFailureDto::Cancelled),
        TurnOutcome::Interrupted { interrupt, .. } => {
            match interrupt {
                ChatInterrupt::Note(proposal) => AgentEnd::Proposal(note_proposal_dto(proposal)),
                // Asked in the reply; the answer is the next message.
                ChatInterrupt::Question(question) => AgentEnd::Question(question),
            }
        }
    };
    Ok(AgentReply {
        end,
        steps: log.into_steps(),
        exchanges: saved_exchanges(turn.store.exchanges),
    })
}

/// Draws a chat turn's events as chat reply events.
struct ChatSink<'a>(&'a mut (dyn FnMut(ChatReplyEventDto) + Send));

impl TurnSink for ChatSink<'_> {
    fn line(&mut self, text: &str) {
        (self.0)(ChatReplyEventDto::Delta {
            text: format!("{text}\n"),
        });
    }
    fn step(&mut self, text: &str) {
        (self.0)(ChatReplyEventDto::Step {
            text: text.to_owned(),
        });
    }
    fn progress(&mut self, text: &str) {
        (self.0)(ChatReplyEventDto::Progress {
            text: text.to_owned(),
        });
    }
    // Chat sends no messages during a reply, so nothing is ever steered here.
    fn steered(&mut self, text: &str) {
        self.step(text);
    }
    fn approval(&mut self, approval: &sendril_agent::FileApproval) {
        (self.0)(ChatReplyEventDto::Approval {
            approval: approval_dto(approval),
        });
    }
    fn file_changed(&mut self, change: &sendril_agent::FileChange) {
        let (added, removed) = line_counts(change);
        (self.0)(ChatReplyEventDto::FileChanged {
            path: change.path.clone(),
            diff: change.diff.clone(),
            added,
            removed,
            created: change.before.is_none(),
        });
    }
}

/// The exchanges worth saving with a reply: the calls and their results, without the final answer
/// (saved as the reply's text), the newest within [`MAX_SAVED_EXCHANGE_BYTES`].
fn saved_exchanges(mut exchanges: Vec<Message>) -> Vec<Message> {
    if matches!(exchanges.last(), Some(Message::Assistant { calls, .. }) if calls.is_empty()) {
        exchanges.pop();
    }
    if !exchanges
        .iter()
        .any(|message| matches!(message, Message::Assistant { calls, .. } if !calls.is_empty()))
    {
        return Vec::new();
    }
    fit_messages(&exchanges, MAX_SAVED_EXCHANGE_BYTES)
}

/// The chat's turn host: the chat role asked about the conversation and this answer's exchanges.
pub(crate) type ChatTurn<'a, G> = AgentTurnHost<'a, G, ChatStore>;

/// A turn that asks the chat role about `conversation` (the question, rendered however the host
/// words it), with no images and the thinking left to the endpoint.
pub(crate) fn chat_turn<'a, G>(
    generator: &'a G,
    system_prompt: String,
    conversation: String,
    tools: (ToolCalling, Vec<ToolSpec>),
    cancellation: &CancellationToken,
) -> ChatTurn<'a, G> {
    AgentTurnHost::new(
        generator,
        ChatStore {
            conversation,
            exchanges: Vec::new(),
            cancellation: cancellation.clone(),
            sent: StablePrefix::default(),
        },
        TurnSettings {
            system_prompt,
            tools,
            thinking: ThinkingRequest::Background,
            images: Vec::new(),
            dialect: Dialect::canonical(),
        },
        cancellation.clone(),
    )
}

/// The chat's conversation while a turn runs.
pub(crate) struct ChatStore {
    /// The conversation up to the person's question; always sent whole.
    conversation: String,
    /// This answer's replies, results and notes, oldest first.
    pub(crate) exchanges: Vec<Message>,
    cancellation: CancellationToken,
    /// What of the conversation was sent before, so each call extends the last (task 0465).
    sent: StablePrefix,
}

impl ConversationStore for ChatStore {
    /// The conversation and as many of the newest exchanges as fit: whole replies with their
    /// results, the oldest left out first with a note.
    fn messages(&self) -> Vec<Message> {
        let mut all = Vec::with_capacity(self.exchanges.len() + 1);
        all.push(Message::User(self.conversation.clone()));
        all.extend(self.exchanges.iter().cloned());
        self.sent
            .view(&all, self.conversation.len() + MAX_EXCHANGE_BYTES)
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.exchanges.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning,
        });
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        let text = truncate_to_bytes(text, MAX_TOOL_BYTES);
        self.exchanges.push(Message::result(call, text));
    }

    fn push_result_with_images(
        &mut self,
        call: &ToolCallRecord,
        text: &str,
        images: Vec<sendril_agent::ImagePart>,
    ) {
        let text = truncate_to_bytes(text, MAX_TOOL_BYTES);
        self.exchanges
            .push(Message::result(call, text).with_images(images));
    }

    fn push_note(&mut self, text: &str) {
        self.exchanges.push(Message::Note(text.to_owned()));
    }

    fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    fn raw(&self) -> Vec<Message> {
        let mut all = Vec::with_capacity(self.exchanges.len() + 1);
        all.push(Message::User(self.conversation.clone()));
        all.extend(self.exchanges.iter().cloned());
        all
    }

    fn budget(&self) -> usize {
        self.conversation.len() + MAX_EXCHANGE_BYTES
    }

    fn replace_tail(&mut self, after: usize, expected_len: usize, tail: Vec<Message>) -> bool {
        // The question is the only message the chat sends as the person's; the exchanges follow.
        if after != 0 || expected_len != self.exchanges.len() + 1 {
            return false;
        }
        self.exchanges = tail;
        self.sent.reset();
        true
    }
}

#[cfg(test)]
mod tests {
    use sendril_agent::{OMITTED_NOTE, render_text};
    use serde_json::json;

    use super::*;
    use crate::agent::agent_host::generation_parts;

    struct NoModel;

    fn turn() -> ChatTurn<'static, NoModel> {
        static CANCEL: std::sync::OnceLock<CancellationToken> = std::sync::OnceLock::new();
        chat_turn(
            &NoModel,
            String::new(),
            "Person: what is in the big file?\n".to_owned(),
            (ToolCalling::Text, Vec::new()),
            CANCEL.get_or_init(CancellationToken::new),
        )
    }

    fn call(n: usize) -> ToolCallRecord {
        ToolCallRecord {
            id: format!("c{n}"),
            name: "read_file".into(),
            arguments: json!({"path": n.to_string()}),
        }
    }

    fn reply(turn: &mut ChatTurn<'_, NoModel>, text: &str, calls: &[ToolCallRecord]) {
        turn.store.exchanges.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning: None,
        });
    }

    fn result(turn: &mut ChatTurn<'_, NoModel>, call: &ToolCallRecord, text: &str) {
        turn.store.exchanges.push(Message::result(call, text));
    }

    #[test]
    fn the_question_stays_when_old_tool_results_drop_out() {
        let mut turn = turn();
        for n in 0..40 {
            reply(&mut turn, &format!("TOOL read {n}"), &[call(n)]);
            result(
                &mut turn,
                &call(n),
                &format!("{n}{}", "x".repeat(10 * 1024)),
            );
        }
        let transcript = render_text(&turn.store.messages());
        assert!(transcript.starts_with("Person: what is in the big file?\n"));
        assert!(transcript.contains(OMITTED_NOTE));
        assert!(transcript.contains("Tool result:\n39"));
        assert!(!transcript.contains("Tool result:\n0x"));
        assert!(transcript.len() <= turn.store.conversation.len() + MAX_EXCHANGE_BYTES + 1024);
    }

    #[test]
    fn the_newest_result_is_kept_even_when_it_alone_is_large() {
        let mut turn = turn();
        reply(&mut turn, "small", &[call(0)]);
        result(&mut turn, &call(0), "small");
        reply(&mut turn, "big", &[call(1)]);
        turn.store.exchanges.push(Message::result(
            &call(1),
            "y".repeat(MAX_EXCHANGE_BYTES + 10),
        ));
        let messages = turn.store.messages();
        assert!(matches!(&messages[0], Message::User(text) if text.starts_with("Person:")));
        assert!(
            matches!(messages.last(), Some(Message::ToolResult { call_id, .. }) if call_id == "c1")
        );
    }

    #[test]
    fn natively_the_question_is_the_prompt_and_the_exchanges_follow_as_messages() {
        let mut turn = turn();
        turn.settings_mut().tools.0 = ToolCalling::Native;
        reply(&mut turn, "Let me look.", &[call(0)]);
        result(&mut turn, &call(0), "content");
        let (prompt, followups) = generation_parts(turn.store.messages(), ToolCalling::Native);
        assert_eq!(prompt, turn.store.conversation);
        assert_eq!(followups.len(), 2);
        assert!(matches!(&followups[1], Message::ToolResult { call_id, .. } if call_id == "c0"));
    }
}
