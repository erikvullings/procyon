//! One turn of an agent: ask the model, stream the answer, run the tools it calls, give it the
//! results, and ask again, until it answers in plain text or a tool stops the turn for the person.
//!
//! The host supplies the model and owns the conversation ([`TurnHost`]); the loop owns the bounds
//! ([`TurnOptions`]), the streaming of the answer without the tool-call lines, the order and
//! concurrency of tool runs, and the steps shown to the person.

use std::borrow::Cow;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use futures::channel::mpsc;
use futures::future::{Either, select};
use futures::stream;

use crate::change::FileChange;
use crate::footprint::{Footprint, Scope};
use crate::hooks::{AfterTool, BeforeTool, Hook, HookCall, OnPrompt, TurnEndInfo};
use crate::message::{ToolCallRecord, not_run_limit_result};
use crate::outcome::{CallOutcome, CallReport};
use crate::output::OutputHandle;
use crate::paths::{git_internal_refusal, is_git_internal};
use crate::policy::{CallFacts, PermissionRequest, Policy, Verdict};
use crate::registry::{ParsedCall, ToolCalling, ToolRegistry};
use crate::reply::{FinishReason, ModelReply, Reasoning, RetryNotice};
use crate::signal::Repair;
use crate::stream::LineStreamer;
use crate::text::truncate_to_bytes;
use crate::tool::{ToolContext, ToolOutcome, ToolOutput};
use crate::usage::{TokenUsage, UsageReport, estimate_tokens};

/// The model and the conversation of one agent.
#[async_trait]
pub trait TurnHost: Send {
    /// Why the model could not answer (the host's own error type).
    type Error: Send;

    /// The model's next reply to the conversation so far, reported piece by piece to `sink`, which
    /// is also told when the call is asked again after a failure (task 0464).
    async fn generate(&mut self, sink: &mut dyn ReplySink) -> Result<ModelReply, Self::Error>;
    /// How the host's endpoint calls tools (task 0463). With [`ToolCalling::Native`] only the
    /// calls of [`ModelReply::calls`] run and the text is never read for calls; with
    /// [`ToolCalling::Text`] (the default) they are the `TOOL` lines of the text.
    fn calling(&self) -> ToolCalling {
        ToolCalling::Text
    }
    /// Records the model's reply and the calls the loop runs from it, with the reasoning that came
    /// with it. Every recorded call gets exactly one result: from the loop through
    /// [`push_result`](Self::push_result), or, for the call that interrupted the turn, from the
    /// host later.
    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    );
    /// Records the result of one call.
    fn push_result(&mut self, call: &ToolCallRecord, text: &str);
    /// Records a result that carries images (task 0472). A host that cannot show images to the
    /// model keeps this default, which records the text alone.
    fn push_result_with_images(
        &mut self,
        call: &ToolCallRecord,
        text: &str,
        images: Vec<crate::message::ImagePart>,
    ) {
        let _ = images;
        self.push_result(call, text);
    }
    /// Records a message from the loop to the model (a nudge to go on).
    fn push_note(&mut self, text: &str);
    /// Makes room in the conversation before the next call (task 0467). Returns what it did, or
    /// `None` when nothing was needed or possible; a host that cannot compact leaves this alone and
    /// bounds the conversation when it builds the prompt.
    async fn compact(&mut self, reason: CompactReason) -> Result<Option<Compacted>, Self::Error> {
        let _ = reason;
        Ok(None)
    }

    /// Whether the person stopped the request.
    fn is_cancelled(&self) -> bool;
    /// Messages the person sent while the turn was running (task 0355), oldest first. The host
    /// records each in the conversation as a person message before returning it; the loop asks
    /// after every round of tool calls and before it accepts a final answer, so a message never
    /// interrupts a running tool. The default has none.
    fn take_steering(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// What the call that [`generate`](Self::generate) just answered used, when the provider
    /// reported it (task 0398). Asked once after every call; the default reports nothing, and
    /// the loop then estimates the output.
    fn take_usage(&mut self) -> Option<TokenUsage> {
        None
    }
}

/// Why the loop asks a host to make room in the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompactReason {
    /// The last call took more of the window than the turn allows.
    Window {
        /// Tokens the last call took.
        input: u64,
    },
    /// The window is not known: the host judges by the size of the conversation.
    Size,
}

/// What a host did to make room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Compacted {
    /// About how many tokens the conversation took before.
    pub before: u64,
    /// And after.
    pub after: u64,
}

/// Where a host reports a reply while the model writes it.
pub trait ReplySink: Send {
    /// A piece of the reply's text.
    fn delta(&mut self, text: &str);
    /// The model call failed and is asked again (task 0464). With [`RetryNotice::restart`] the
    /// text reported so far is void: the new attempt writes the reply from the start.
    fn retrying(&mut self, notice: RetryNotice);
}

/// A sink that drops everything, for hosts that only want the reply.
pub struct NoSink;

impl ReplySink for NoSink {
    fn delta(&mut self, _: &str) {}
    fn retrying(&mut self, _: RetryNotice) {}
}

/// Progress the person sees while the turn runs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnEvent {
    /// A finished line of the answer.
    Line(String),
    /// A tool ran; its step line.
    Step(String),
    /// A call finished, or was skipped, with its typed outcome (task 0412). Reported for every
    /// call the model made, beside the [`Step`](Self::Step) line of those that ran.
    Call(CallReport),
    /// What a tool that is still running is doing (see [`ToolContext::report`]). Each report
    /// replaces the one before; the tool's [`Step`](Self::Step) replaces the last.
    Progress(String),
    /// The model kept making a call after a repetition warning.
    LoopStopped(String),
    /// A message the person sent during the turn reached the model ([`TurnHost::take_steering`]).
    Steered(String),
    /// A background process the model started ended, and the model was told
    /// ([`CommandRunner::finished`](crate::CommandRunner::finished), task 0572).
    ProcessEnded {
        /// The line for the person.
        step: String,
        /// What the model got.
        notice: String,
    },
    /// A call changed a file (task 0367). Host-only: the model's result for the call is its text,
    /// not this diff.
    FileChanged(FileChange),
    /// A call waits for the person to approve a change (task 0371). The host shows it and the call
    /// goes on once they answer through the host's own channel.
    Approval(crate::FileApproval),
    /// Something about the tool sources the person may want to know (task 0370): an out-of-date
    /// tool list ignored, a source that went away.
    SourceNote(String),
    /// A hook decided something or failed (task 0394): a call blocked or changed, a result
    /// annotated, a note added, a hook that broke.
    Hook(String),
    /// A model call finished: its tokens and the turn's total so far (task 0398).
    Usage(UsageReport),
    /// The conversation was made smaller inside the turn (task 0467): `before` and `after` are
    /// about how many tokens it took.
    Compacted {
        /// Before.
        before: u64,
        /// After.
        after: u64,
    },
    /// The loop asked the model to go on after a reply without calls, or the reply after such a
    /// nudge made calls (task 0471).
    Nudge {
        /// `open_items`, `complete` or `phrase`.
        kind: &'static str,
        /// `false` when the nudge is sent, `true` when the next reply made calls.
        followed: bool,
    },
    /// A model call failed and is asked again (task 0464). With `restart` the text of the reply
    /// shown so far is replaced by the new attempt's.
    Retrying {
        /// The attempt that comes next, the first request being 1.
        attempt: u32,
        /// Why the last one failed.
        reason: String,
        /// How long until the next request, in milliseconds.
        wait_ms: u64,
        /// Whether the reply shown so far starts over.
        restart: bool,
    },
}

/// How a turn ended.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnEnd<I> {
    /// The model answered in plain text.
    Answer(String),
    /// The model replied with nothing.
    EmptyReply,
    /// The model's reply was cut off at its output limit, again after it was asked to go on. What
    /// it wrote is kept in the conversation.
    CutOff,
    /// The person stopped the request.
    Cancelled,
    /// The model kept calling tools until [`TurnOptions::max_steps`].
    StepLimit,
    /// Repetition guard stopped further tool execution.
    LoopStopped(String),
    /// A tool stopped the turn for the person. Its call has no result in the conversation yet: the
    /// host records what happened as that call's result and may run the turn again.
    Interrupted {
        /// The call that stopped the turn.
        call: ToolCallRecord,
        /// What the tool asks of the person.
        interrupt: I,
    },
}

impl<I> TurnEnd<I> {
    /// The stable name of how the turn ended, as [`TurnEndInfo::kind`] gives it.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Answer(_) => "answer",
            Self::EmptyReply => "empty_reply",
            Self::CutOff => "cut_off",
            Self::Cancelled => "cancelled",
            Self::StepLimit => "step_limit",
            Self::LoopStopped(_) => "loop_stopped",
            Self::Interrupted { .. } => "interrupted",
        }
    }
}

/// What the model is told when its reply was ended at a call that waited for the person and the
/// person's answer let the turn go on (task 0468).
pub const REPLY_ENDED_NOTE: &str =
    "Your reply was ended after that call. Go on with what you meant to do next.";

/// Whether a reply without calls, after tool work, should be sent back, and the note for it. The
/// signals are structural first (task 0471): items still open on the plan board, then a model
/// that has the `complete` tool and did not say it was done; the phrase list is the last resort.
fn nudge_for<I>(
    options: &TurnOptions,
    registry: &ToolRegistry<I>,
    ctx: &ToolContext<'_>,
    nudge: &ContinueNudge,
    reply: &str,
    settled: bool,
) -> Option<(&'static str, String)> {
    if let Some(board) = ctx.plan {
        let open = board.open_items();
        if !open.is_empty() {
            let shown: Vec<&str> = open.iter().take(5).map(String::as_str).collect();
            return Some((
                "open_items",
                format!(
                    "Open items: {}. Continue with the next one, or say why you stopped.",
                    shown.join("; ")
                ),
            ));
        }
    }
    if registry.contains("complete") && !settled {
        return Some((
            "complete",
            "You made no tool call and did not call complete. Call the next tool if steps are \
             left; if the task is done, call complete with a summary."
                .to_owned(),
        ));
    }
    if options.profile.phrase_nudge && (nudge.promises_more)(reply) {
        return Some(("phrase", nudge.message.to_string()));
    }
    None
}

/// Rounds between two compactions of one turn.
const COMPACT_EVERY_ROUNDS: usize = 4;

/// What the model is told when its reply stopped at the output limit.
pub const CUT_OFF_NOTE: &str = "Your reply was cut off; continue exactly where you stopped.";

/// Asks a model that announced more work without calling a tool to go on.
#[derive(Debug, Clone)]
pub struct ContinueNudge {
    /// Whether a reply promises more work.
    pub promises_more: fn(&str) -> bool,
    /// What the model is told.
    pub message: Cow<'static, str>,
    /// Most nudges in one turn.
    pub max: usize,
}

impl Default for ContinueNudge {
    fn default() -> Self {
        Self {
            promises_more: announces_more_work,
            message: Cow::Borrowed(
                "You said you would continue, but you made no tool call, so nothing happened. \
                 Call the next tool now. Only if the whole task is complete, give the final result.",
            ),
            max: 3,
        }
    }
}

/// Model-specific adjustments a host chooses for its model. The default is neutral and follows
/// the host's other options; the harness ships no per-model table, because no measurement has
/// shown one to help (task 0360's evaluation, task 0388).
#[derive(Debug, Clone, Copy)]
pub struct ModelProfile {
    /// Short prompt notes for the model's tool dialect.
    pub prompt_notes: &'static str,
    /// Preferred calling mode, subject to host capabilities.
    pub preferred_calling: Option<crate::ToolCalling>,
    /// Optional cap on bytes returned from a tool call.
    pub max_result_bytes: Option<usize>,
    /// Whether to use the host's parallelism limit.
    pub parallel_calls: Option<bool>,
    /// In the text protocol, ends the reply as soon as a call that stops the turn for the person
    /// is complete: what the model would write after it is thrown away (task 0468).
    pub stop_at_interrupt: bool,
    /// Whether a reply that sounds like it promises more work, but has no call, is asked to go
    /// on. The structural signals (open todos, the `complete` tool, the finish reason) come
    /// first; this phrase list is the last resort and can be turned off where the friction
    /// statistics show it does nothing (task 0471).
    pub phrase_nudge: bool,
}

impl Default for ModelProfile {
    fn default() -> Self {
        Self {
            prompt_notes: "",
            preferred_calling: None,
            max_result_bytes: None,
            parallel_calls: None,
            stop_at_interrupt: true,
            phrase_nudge: true,
        }
    }
}

impl ModelProfile {
    /// Adds the model dialect notes to the system prompt.
    pub fn append_prompt_notes(self, prompt: &mut String) {
        if !self.prompt_notes.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(self.prompt_notes);
        }
    }

    /// Calling mode to use given support reported by the endpoint.
    pub fn calling(self, native_supported: bool) -> crate::ToolCalling {
        if native_supported && self.preferred_calling != Some(crate::ToolCalling::Text) {
            crate::ToolCalling::Native
        } else {
            crate::ToolCalling::Text
        }
    }
}

/// A function applied to every tool result before the model sees it. It may capture state (a
/// session's redaction rules), which a plain `fn` pointer cannot.
#[derive(Clone)]
pub struct ResultFilter(std::sync::Arc<dyn Fn(&str) -> String + Send + Sync>);

impl ResultFilter {
    /// A filter running `filter`.
    pub fn new(filter: impl Fn(&str) -> String + Send + Sync + 'static) -> Self {
        Self(std::sync::Arc::new(filter))
    }

    /// `text` as the model should see it.
    #[must_use]
    pub fn apply(&self, text: &str) -> String {
        (self.0)(text)
    }
}

impl std::fmt::Debug for ResultFilter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ResultFilter(..)")
    }
}

/// The bounds and messages of a turn.
#[derive(Debug, Clone)]
pub struct TurnOptions {
    /// Capability and context adjustments for the selected model.
    pub profile: ModelProfile,
    /// Most model replies with tool calls in one turn. The default is no bound: a model that
    /// is still making progress is not cut off, and the repeat guard, the context bound and the
    /// person's cancel end a turn that is not.
    pub max_steps: usize,
    /// Most calls run from one reply; later ones are ignored.
    pub max_calls_per_reply: usize,
    /// Most calls of one reply running at the same time (calls whose footprints conflict never
    /// do).
    pub max_concurrent_calls: usize,
    /// Longest tool result the model sees, in bytes; a longer one is cut with a note. `None`
    /// leaves the bound to the tools and the host.
    pub max_result_bytes: Option<usize>,
    /// Applied to every tool result before the model sees it (for example secret redaction).
    pub filter_result: Option<ResultFilter>,
    /// Asks a model that only announced more work to go on; `None` takes such a reply as the answer.
    pub nudge: Option<ContinueNudge>,
    /// The result of the calls of a reply that did not run because an earlier call stopped the
    /// turn.
    pub skipped_calls_message: Cow<'static, str>,
    /// Most times a structured turn sends an answer that does not fit back to the model
    /// ([`run_structured_turn`]).
    pub structured_reprompts: usize,
    /// What may run without asking (task 0391), decided before every call. `None` leaves every
    /// decision to the tools themselves, as before policies existed.
    pub policy: Option<Policy>,
    /// Lifecycle hooks (task 0394), run in order.
    pub hooks: Vec<Arc<dyn Hook>>,
    /// Longest a single hook call may take; a slower one counts as failed.
    pub hook_timeout: Duration,
    /// The person's prompt, which `on_prompt` hooks see when the turn starts.
    pub prompt: Option<String>,
    /// The model's window in tokens. With it the loop asks the host to make room once the last
    /// call took more than [`COMPACT_AT_PERCENT`](crate::compact::COMPACT_AT_PERCENT) of it (task 0467);
    /// without it the host is asked before every call and judges by the size in bytes.
    pub context_window: Option<u64>,
    /// The mode the rest of the turn runs in once the person approves a plan in plan mode (task
    /// 0396); `None` keeps plan mode for the whole turn.
    pub after_plan_mode: Option<crate::policy::PermissionMode>,
}

impl Default for TurnOptions {
    fn default() -> Self {
        Self {
            profile: ModelProfile::default(),
            max_steps: usize::MAX,
            max_calls_per_reply: 8,
            max_concurrent_calls: 4,
            max_result_bytes: Some(64 * 1024),
            filter_result: None,
            nudge: Some(ContinueNudge::default()),
            skipped_calls_message: Cow::Borrowed(
                "Not run: an earlier call of this reply stopped for the person. Call it again if it \
                 is still needed.",
            ),
            structured_reprompts: 2,
            policy: None,
            hooks: Vec::new(),
            hook_timeout: Duration::from_secs(5),
            prompt: None,
            context_window: None,
            after_plan_mode: None,
        }
    }
}

/// Phrases that announce further work, in the app's UI languages (en, nl, de, fr, es, it, pl,
/// pt), lower case. Each is first-person and about going on, so "let me know" or "ik ga ervan
/// uit" do not match.
const PROMISES: &[&str] = &[
    // en
    "i will continue",
    "i'll continue",
    "let me continue",
    "i will proceed",
    "i'll proceed",
    "i will now",
    "i'll now",
    "i will read the",
    "i will start",
    "next, i will",
    "next, i'll",
    // nl
    "ik ga verder",
    "ik ga door",
    "ik zal verder",
    "ik ga nu",
    "ik zal nu",
    "ik lees nu",
    "ik begin met",
    "ik begin nu",
    "nu ga ik",
    "vervolgens ga ik",
    // de
    "ich werde fortfahren",
    "ich fahre fort",
    "ich mache weiter",
    "ich werde nun",
    "ich werde jetzt",
    "ich lese jetzt",
    "ich lese nun",
    "ich beginne mit",
    "als nächstes werde ich",
    "jetzt werde ich",
    // fr
    "je vais continuer",
    "je continue avec",
    "je vais poursuivre",
    "je vais maintenant",
    "je vais lire",
    "je vais commencer",
    "je commence par",
    "ensuite, je vais",
    // es
    "voy a continuar",
    "continuaré",
    "procederé",
    "ahora voy a",
    "voy a leer",
    "voy a empezar",
    "empezaré",
    "a continuación, voy a",
    // it
    "continuerò",
    "procederò",
    "ora leggo",
    "ora procedo",
    "inizierò",
    "adesso leggo",
    "vado avanti",
    "passo ora",
    // pl
    "będę kontynuować",
    "kontynuuję",
    "teraz przeczytam",
    "przejdę teraz",
    "przechodzę do",
    "zacznę od",
    "teraz sprawdzę",
    // pt
    "vou continuar",
    "continuarei",
    "prosseguirei",
    "agora vou",
    "vou ler",
    "vou começar",
    "começarei",
];

/// Whether the end of a reply promises further work ("I will continue with the remaining files",
/// "Ik ga nu de andere bestanden lezen"). Two signals, both in the last 240 characters: a
/// promise in one of the app's UI languages, or a reply that ends with a colon, which introduces
/// something that never came (a list, the next step) in any language. The loop asks only after
/// the model used a tool in the turn, so a question answered with a colon-ended line is not at
/// risk. Hosts with other needs supply their own [`ContinueNudge`].
pub fn announces_more_work(reply: &str) -> bool {
    let trimmed = reply.trim_end();
    if trimmed.ends_with(':') || trimmed.ends_with('：') {
        return true;
    }
    let start = trimmed
        .char_indices()
        .rev()
        .nth(239)
        .map_or(0, |(index, _)| index);
    let tail = trimmed[start..].to_lowercase().replace('\u{2019}', "'");
    PROMISES.iter().any(|promise| tail.contains(promise))
}

/// Runs model replies and tool calls until the turn ends. `on_event` sees every answer line and
/// every step.
pub async fn run_turn<H, I>(
    host: &mut H,
    registry: &ToolRegistry<I>,
    ctx: &ToolContext<'_>,
    options: &TurnOptions,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
) -> Result<TurnEnd<I>, H::Error>
where
    H: TurnHost,
    I: Send + 'static,
{
    let end = match drive(host, registry, ctx, options, on_event, None).await? {
        Finish::Turn(end) => end,
        // Only a turn with an output spec produces these.
        Finish::Output(_) | Finish::Rejected(_) => TurnEnd::StepLimit,
    };
    let answer = match &end {
        TurnEnd::Answer(text) => Some(text.as_str()),
        _ => None,
    };
    let kind = end.kind();
    fire_turn_end(options, TurnEndInfo { kind, answer }, on_event).await;
    Ok(end)
}

/// Tells the `on_turn_end` hooks how the turn ended.
async fn fire_turn_end(
    options: &TurnOptions,
    info: TurnEndInfo<'_>,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
) {
    for hook in &options.hooks {
        if let Err(problem) = guarded(options, hook.on_turn_end(info)).await {
            on_event(TurnEvent::Hook(failed_line(hook.as_ref(), &problem)));
        }
    }
}

fn failed_line(hook: &dyn Hook, problem: &str) -> String {
    format!("Hook {} failed: {problem}", hook.name())
}

/// Runs one hook call within the time limit, turning a panic or a timeout into an error, so a
/// broken hook never stops the turn.
async fn guarded<T>(
    options: &TurnOptions,
    call: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    use futures::FutureExt as _;
    match tokio::time::timeout(
        options.hook_timeout,
        std::panic::AssertUnwindSafe(call).catch_unwind(),
    )
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("it panicked".to_owned()),
        Err(_) => Err(format!("it took longer than {:?}", options.hook_timeout)),
    }
}

/// Runs the `before_tool` hooks on one call: the call as it goes on (arguments possibly changed)
/// and, when a hook refused it, why.
async fn before_hooks<I>(
    options: &TurnOptions,
    mut call: ParsedCall<I>,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
) -> (ParsedCall<I>, Option<String>) {
    for hook in &options.hooks {
        let decision = guarded(
            options,
            hook.before_tool(HookCall {
                tool: &call.name,
                arguments: &call.args,
            }),
        )
        .await;
        match decision {
            Ok(BeforeTool::Proceed) => {}
            Ok(BeforeTool::Deny(reason)) => {
                on_event(TurnEvent::Hook(format!(
                    "Hook {} blocked {}: {reason}",
                    hook.name(),
                    call.name
                )));
                let refusal = format!("blocked by hook {}: {reason}", hook.name());
                return (call, Some(refusal));
            }
            Ok(BeforeTool::Modify(arguments)) => {
                on_event(TurnEvent::Hook(format!(
                    "Hook {} changed the arguments of {}",
                    hook.name(),
                    call.name
                )));
                call.args = arguments;
            }
            Err(problem) => on_event(TurnEvent::Hook(failed_line(hook.as_ref(), &problem))),
        }
    }
    (call, None)
}

/// Runs the `after_tool` hooks on one result; the result with their notes appended.
async fn after_hooks(
    options: &TurnOptions,
    record: &ToolCallRecord,
    mut text: String,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
) -> String {
    for hook in &options.hooks {
        let call = HookCall {
            tool: &record.name,
            arguments: &record.arguments,
        };
        match guarded(options, hook.after_tool(call, &text)).await {
            Ok(AfterTool::Keep) => {}
            Ok(AfterTool::Annotate(note)) => {
                on_event(TurnEvent::Hook(format!(
                    "Hook {} added a note to {}: {note}",
                    hook.name(),
                    record.name
                )));
                text.push_str(&format!("\n[Note from hook {}: {note}]", hook.name()));
            }
            Err(problem) => on_event(TurnEvent::Hook(failed_line(hook.as_ref(), &problem))),
        }
    }
    text
}

/// How a turn that must end with a value of type `T` ended (task 0368).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StructuredEnd<T, I> {
    /// The model gave a final answer that fits `T`.
    Structured(T),
    /// The model kept giving answers that do not fit, past the reprompt budget; `problem` is the
    /// last one. The host decides what to show: nothing unvalidated reaches the person.
    Invalid {
        /// What was wrong with the last attempt.
        problem: String,
    },
    /// The turn ended some other way (cancelled, interrupted, step limit, ...).
    Other(TurnEnd<I>),
}

/// [`run_turn`] for a turn that must end with a `T`: the model finishes by calling the tool
/// `output` names (see [`ToolRegistry::register_output`]), or, on an endpoint that does not call
/// tools, by answering with a JSON object. An answer that does not fit `T`'s schema, or is plain
/// text, is sent back with the problem named, at most [`TurnOptions::structured_reprompts`] times.
/// The final answer is never run as a tool and does not count toward `max_steps`.
pub async fn run_structured_turn<T, H, I>(
    host: &mut H,
    registry: &ToolRegistry<I>,
    output: &OutputHandle,
    ctx: &ToolContext<'_>,
    options: &TurnOptions,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
) -> Result<StructuredEnd<T, I>, H::Error>
where
    T: DeserializeOwned,
    H: TurnHost,
    I: Send + 'static,
{
    let check = |value: &Value| -> Result<Value, String> {
        let mut value = value.clone();
        crate::registry::check_argument_names(&output.schema, &value)?;
        crate::schema_check::validate(&output.schema, &value)?;
        crate::schema_check::whole_floats_to_integers(&output.schema, &mut value);
        serde_json::from_value::<T>(value.clone()).map_err(|error| error.to_string())?;
        Ok(value)
    };
    let spec = OutputSpec {
        name: output.name,
        hint: crate::registry::arguments_hint(&output.schema),
        check: &check,
    };
    let (end, kind) = match drive(host, registry, ctx, options, on_event, Some(&spec)).await? {
        Finish::Turn(end) => {
            let kind = turn_end_kind(&end);
            (StructuredEnd::Other(end), kind)
        }
        Finish::Rejected(problem) => (StructuredEnd::Invalid { problem }, "invalid_answer"),
        Finish::Output(value) => match serde_json::from_value::<T>(value) {
            Ok(answer) => (StructuredEnd::Structured(answer), "structured_answer"),
            Err(error) => (
                StructuredEnd::Invalid {
                    problem: error.to_string(),
                },
                "invalid_answer",
            ),
        },
    };
    fire_turn_end(options, TurnEndInfo { kind, answer: None }, on_event).await;
    Ok(end)
}

fn turn_end_kind<I>(end: &TurnEnd<I>) -> &'static str {
    match end {
        TurnEnd::Answer(_) => "answer",
        TurnEnd::EmptyReply => "empty_reply",
        TurnEnd::CutOff => "cut_off",
        TurnEnd::Cancelled => "cancelled",
        TurnEnd::StepLimit => "step_limit",
        TurnEnd::LoopStopped(_) => "loop_stopped",
        TurnEnd::Interrupted { .. } => "interrupted",
    }
}

/// What the loop needs to read a structured answer.
struct OutputSpec<'a> {
    name: &'static str,
    hint: String,
    /// Validates a candidate answer; the problem is worded for the model.
    check: &'a (dyn Fn(&Value) -> Result<Value, String> + Sync),
}

/// How [`drive`] ended.
enum Finish<I> {
    Turn(TurnEnd<I>),
    Output(Value),
    Rejected(String),
}

async fn drive<H, I>(
    host: &mut H,
    registry: &ToolRegistry<I>,
    ctx: &ToolContext<'_>,
    options: &TurnOptions,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
    output: Option<&OutputSpec<'_>>,
) -> Result<Finish<I>, H::Error>
where
    H: TurnHost,
    I: Send + 'static,
{
    let mut limits = options.clone();
    if options.profile.parallel_calls == Some(false) {
        limits.max_concurrent_calls = 1;
    }
    if let Some(maximum) = options.profile.max_result_bytes {
        limits.max_result_bytes = Some(
            options
                .max_result_bytes
                .map_or(maximum, |host| host.min(maximum)),
        );
    }
    let options = &limits;
    if let Some(prompt) = &options.prompt {
        for hook in &options.hooks {
            match guarded(options, hook.on_prompt(prompt)).await {
                Ok(OnPrompt::Continue) => {}
                Ok(OnPrompt::Note(note)) => {
                    on_event(TurnEvent::Hook(format!(
                        "Hook {} added a note: {note}",
                        hook.name()
                    )));
                    host.push_note(&note);
                }
                Err(problem) => on_event(TurnEvent::Hook(failed_line(hook.as_ref(), &problem))),
            }
        }
    }
    let mut repeats = RepeatedCalls::default();
    let mut worked = false;
    let mut nudges = 0;
    let mut reprompts = 0;
    let mut cut_offs = 0;
    // Replies asked for so far, for call ids; `step` counts only those that count toward the limit.
    let mut round = 0;
    let mut step = 0;
    let mut spent = TokenUsage::default();
    // Tokens the last call took, and the round before which no new compaction is tried.
    let mut last_input = 0_u64;
    let mut compact_from = 0;
    let mut stopped_at: Option<usize> = None;
    // What the last nudge was for, until the next reply shows whether it led to calls.
    let mut last_nudge: Option<&'static str> = None;
    // Whether the model called `complete`, and whether it was asked to (task 0471).
    let mut completed = false;
    let mut complete_asked = false;
    while step < options.max_steps {
        let this_round = round;
        round += 1;
        step += 1;
        if host.is_cancelled() {
            return Ok(Finish::Turn(TurnEnd::Cancelled));
        }
        deliver_finished(host, ctx, options, on_event).await;
        if this_round > 0 && this_round >= compact_from {
            let reason = match options.context_window {
                Some(window) if last_input > 0 => (last_input.saturating_mul(100)
                    > window.saturating_mul(crate::compact::COMPACT_AT_PERCENT as u64))
                .then_some(CompactReason::Window { input: last_input }),
                _ => Some(CompactReason::Size),
            };
            if let Some(reason) = reason
                && let Some(done) = host.compact(reason).await?
            {
                compact_from = this_round + COMPACT_EVERY_ROUNDS;
                on_event(TurnEvent::Compacted {
                    before: done.before,
                    after: done.after,
                });
            }
        }
        let mut streamer = LineStreamer::new();
        let native = host.calling() == ToolCalling::Native;
        let (lines, mut incoming) = mpsc::unbounded::<early::EarlyMessage>();
        let mut early = early::Early::new(registry, ctx, options);
        let mut sink = LoopSink {
            streamer: &mut streamer,
            on_event: &mut *on_event,
            lines: (!native && early::Early::<I>::possible(options)).then_some(lines),
            text: String::new(),
            line_start: 0,
        };
        // The reply is written while the calls in it that can start already run (task 0468).
        let model_reply = {
            let generating = host.generate(&mut sink);
            let mut generating = pin!(generating);
            loop {
                let next_message = async {
                    match incoming.next().await {
                        Some(message) => message,
                        None => std::future::pending().await,
                    }
                };
                let wake = match select(
                    generating.as_mut(),
                    select(pin!(next_message), pin!(early.next_done())),
                )
                .await
                {
                    Either::Left((reply, _)) => Wake::Reply(reply),
                    Either::Right((Either::Left((message, _)), _)) => Wake::Message(message),
                    Either::Right(_) => Wake::Idle,
                };
                match wake {
                    Wake::Reply(reply) => break Some(reply),
                    Wake::Message(message) => {
                        if let early::Seen::Stop { end } = early.take(message).await {
                            stopped_at = Some(end);
                            break None;
                        }
                    }
                    Wake::Idle => {}
                }
            }
        };
        // A call that stops the turn for the person ended the reply where it is complete: the
        // rest of what the model would write is not asked for.
        let cut_short = model_reply.is_none();
        let model_reply = match model_reply {
            Some(reply) => reply?,
            None => ModelReply::text_only(
                stopped_at
                    .take()
                    .map_or(String::new(), |end| sink.text[..end].to_owned()),
            ),
        };
        drop(sink);
        streamer.finish(&mut |text| on_event(TurnEvent::Line(text.to_owned())));
        let reported = host.take_usage();
        let ModelReply {
            text: raw,
            calls: native_calls,
            reasoning,
            finish,
        } = model_reply;
        last_input = reported.map_or(0, |usage| usage.input);
        let call = reported.unwrap_or(TokenUsage {
            input: 0,
            output: estimate_tokens(&raw),
            cached: 0,
        });
        spent = spent.plus(call);
        on_event(TurnEvent::Usage(UsageReport {
            call,
            turn: spent,
            estimated: reported.is_none(),
        }));
        let reply = raw.trim();
        // A native endpoint's calls are the calls; its words are never read for calls, so a line
        // it quotes cannot run (task 0463).
        let calls = if native {
            registry.parse_native(&native_calls, options.max_calls_per_reply)
        } else {
            registry.parse_turn(reply, options.max_calls_per_reply)
        };
        // Calls past the limit are recorded and answered, so the model learns they did not run.
        let over_limit: Vec<ToolCallRecord> = native_calls
            .iter()
            .enumerate()
            .skip(options.max_calls_per_reply)
            .map(|(index, call)| {
                let arguments = serde_json::from_str(&call.arguments)
                    .unwrap_or_else(|_| serde_json::Value::String(call.arguments.clone()));
                let (name, arguments) = registry.canonical_call(&call.name, arguments);
                ToolCallRecord {
                    id: Some(call.id.clone())
                        .filter(|id| !id.is_empty())
                        .unwrap_or_else(|| format!("call_{this_round}_{index}")),
                    name,
                    arguments,
                }
            })
            .collect();
        // Held lines looked like a call; they are shown after all when the reply had none (and
        // always on a native endpoint, whose calls are not in the text).
        if native || calls.is_empty() {
            streamer.release_held(&mut |text| on_event(TurnEvent::Line(text.to_owned())));
        } else {
            streamer.discard_held();
        }
        if reply.is_empty() && calls.is_empty() && over_limit.is_empty() {
            return Ok(Finish::Turn(TurnEnd::EmptyReply));
        }
        let records: Vec<ToolCallRecord> = calls
            .iter()
            .enumerate()
            .map(|(index, call)| ToolCallRecord {
                id: call
                    .id
                    .clone()
                    .unwrap_or_else(|| format!("call_{this_round}_{index}")),
                name: call.name.clone(),
                arguments: call.args.clone(),
            })
            .collect();
        host.push_assistant(
            reply,
            &[records.as_slice(), over_limit.as_slice()].concat(),
            reasoning,
        );
        for record in &over_limit {
            let limit = not_run_limit_result(options.max_calls_per_reply);
            push_skipped(host, on_event, record, &limit);
        }
        // A reply that stopped at the output limit is asked to go on once; a second cut-off ends
        // the turn, with what was written kept in the conversation.
        if finish == FinishReason::Length && calls.is_empty() && over_limit.is_empty() {
            if cut_offs == 0 {
                cut_offs += 1;
                host.push_note(CUT_OFF_NOTE);
                step -= 1;
                continue;
            }
            return Ok(Finish::Turn(TurnEnd::CutOff));
        }
        if calls.is_empty() {
            if let Some(output) = output {
                // A plain-text answer: a JSON object that fits is the answer, anything else is
                // sent back. Neither counts toward the step limit.
                let problem = match crate::output::extract_json_object(reply) {
                    Some(value) => match (output.check)(&value) {
                        Ok(value) => return Ok(Finish::Output(value)),
                        Err(problem) => problem,
                    },
                    None => format!("the answer was text, not a call of {}", output.name),
                };
                reprompts += 1;
                if reprompts > options.structured_reprompts {
                    return Ok(Finish::Rejected(problem));
                }
                host.push_note(&format!(
                    "Give the final answer by calling {} with {}. Problem: {problem}.",
                    output.name, output.hint
                ));
                step -= 1;
                continue;
            }
            if let Some(nudge) = &options.nudge
                && worked
                && nudges < nudge.max
                && let Some((kind, note)) = nudge_for(
                    options,
                    registry,
                    ctx,
                    nudge,
                    reply,
                    completed || complete_asked,
                )
            {
                nudges += 1;
                if kind == "complete" {
                    complete_asked = true;
                }
                last_nudge = Some(kind);
                on_event(TurnEvent::Nudge {
                    kind,
                    followed: false,
                });
                host.push_note(&note);
                continue;
            }
            // A message sent while the model wrote its answer is answered in the same turn.
            if deliver_steering(host, on_event) {
                continue;
            }
            // So is the end of a background process, which the model may have been waiting for.
            // Without a step left to read it the report stays for the next turn.
            if step < options.max_steps && deliver_finished(host, ctx, options, on_event).await {
                continue;
            }
            return Ok(Finish::Turn(TurnEnd::Answer(reply.to_owned())));
        }
        if let Some(kind) = last_nudge.take() {
            on_event(TurnEvent::Nudge {
                kind,
                followed: true,
            });
        }
        completed |= calls.iter().any(|call| call.name == "complete");
        // What started early and matches the calls as read from the whole reply.
        let mut ready = early.finish(&records, &calls).await;
        worked = true;
        let mut calls = calls;
        let mut records = records;
        // The call of the output tool splits the reply: what comes before runs, the call itself
        // is validated by the loop, what comes after waits for the next reply.
        let answer = output.and_then(|output| {
            let position = calls.iter().position(|call| call.name == output.name)?;
            let after_calls = calls.split_off(position + 1);
            let after_records = records.split_off(position + 1);
            let call = calls.pop()?;
            let record = records.pop()?;
            Some((output, call, record, after_calls, after_records))
        });
        if let Some((output, call, record, after_calls, after_records)) = answer {
            if let Some(end) = run_calls(
                host,
                ctx,
                options,
                calls,
                records,
                (&mut *on_event, &mut repeats),
                &mut ready,
            )
            .await
            {
                for skipped in std::iter::once(&record).chain(&after_records) {
                    push_skipped(host, on_event, skipped, &options.skipped_calls_message);
                }
                return Ok(Finish::Turn(end));
            }
            match (output.check)(&call.args) {
                Ok(value) => {
                    push_result(
                        host,
                        on_event,
                        &record,
                        "Final answer received.",
                        CallOutcome::Ok,
                    );
                    for skipped in &after_records {
                        push_skipped(host, on_event, skipped, crate::message::NOT_RUN_RESULT);
                    }
                    return Ok(Finish::Output(value));
                }
                Err(problem) => {
                    push_result(
                        host,
                        on_event,
                        &record,
                        &format!(
                            "Error: invalid final answer: {problem}. Call {} again with the \
                             problem fixed ({}).",
                            output.name, output.hint
                        ),
                        CallOutcome::InvalidArguments,
                    );
                    reprompts += 1;
                    if let Some(end) = run_calls(
                        host,
                        ctx,
                        options,
                        after_calls,
                        after_records,
                        (&mut *on_event, &mut repeats),
                        &mut ready,
                    )
                    .await
                    {
                        return Ok(Finish::Turn(end));
                    }
                    if reprompts > options.structured_reprompts {
                        return Ok(Finish::Rejected(problem));
                    }
                    step -= 1;
                    continue;
                }
            }
        }
        if let Some(end) = run_calls(
            host,
            ctx,
            options,
            calls,
            records,
            (on_event, &mut repeats),
            &mut ready,
        )
        .await
        {
            return Ok(Finish::Turn(end));
        }
        // The reply was ended at a call that did not stop the turn after all: say so, since the
        // calls the model meant to write after it were never written.
        if cut_short {
            host.push_note(REPLY_ENDED_NOTE);
        }
        deliver_steering(host, on_event);
    }
    Ok(Finish::Turn(TurnEnd::StepLimit))
}

/// Records `text` as the result of `record` and reports the call.
fn push_result<H: TurnHost>(
    host: &mut H,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
    record: &ToolCallRecord,
    text: &str,
    outcome: CallOutcome,
) {
    host.push_result(record, text);
    on_event(TurnEvent::Call(CallReport {
        call: record.clone(),
        outcome,
        duration: Duration::ZERO,
        result: text.to_owned(),
        result_bytes: text.len(),
        edit_tier: None,
        repairs: Vec::new(),
        renamed: Vec::new(),
        repeats_previous: false,
    }));
}

/// Records `text` as the result of a call that never ran, and reports it as skipped.
fn push_skipped<H: TurnHost>(
    host: &mut H,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
    record: &ToolCallRecord,
    text: &str,
) {
    push_result(host, on_event, record, text, CallOutcome::Skipped);
}

/// Gives the model what the person sent meanwhile; whether there was anything.
fn deliver_steering<H: TurnHost>(
    host: &mut H,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
) -> bool {
    let steered = host.take_steering();
    let any = !steered.is_empty();
    for text in steered {
        on_event(TurnEvent::Steered(text));
    }
    any
}

/// Tells the model which background processes ended since it was last told; whether any did
/// (task 0572).
async fn deliver_finished<H: TurnHost>(
    host: &mut H,
    ctx: &ToolContext<'_>,
    options: &TurnOptions,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
) -> bool {
    let Some(runner) = ctx.commands else {
        return false;
    };
    let finished = runner.finished().await;
    for process in &finished {
        let notice = result_for_model(options, &process.message());
        host.push_note(&notice);
        on_event(TurnEvent::ProcessEnded {
            step: process.step(),
            notice,
        });
    }
    !finished.is_empty()
}

const REPEAT_WARNING: &str =
    "This call returned the same result three times. Change your approach before calling it again.";

type CallKey = (String, String);

#[derive(Default)]
struct RepeatedCalls {
    seen: std::collections::HashMap<CallKey, (u64, usize)>,
    /// The call scheduled before the one being looked at, for [`CallReport::repeats_previous`].
    last: Option<CallKey>,
}

impl RepeatedCalls {
    fn key<I>(call: &ParsedCall<I>) -> CallKey {
        let mut args = call
            .tool
            .normalize_arguments(call.args.clone())
            .unwrap_or_else(|_| call.args.clone());
        args.sort_all_objects();
        (call.name.clone(), args.to_string())
    }

    /// Notes `key` as the latest call; whether it is the same as the one before.
    fn follows_itself(&mut self, key: &CallKey) -> bool {
        let repeat = self.last.as_ref() == Some(key);
        self.last = Some(key.clone());
        repeat
    }

    fn should_stop(&self, key: &CallKey) -> bool {
        self.seen.get(key).is_some_and(|(_, count)| *count == 3)
    }

    fn observe(&mut self, key: CallKey, text: &str) -> bool {
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let fingerprint = hasher.finish();
        let (previous, count) = self.seen.entry(key).or_default();
        if *previous != fingerprint {
            *previous = fingerprint;
            *count = 0;
        }
        *count += 1;
        *count == 3
    }
}

/// What a running call tells the loop besides its result.
enum Report {
    Progress(String),
    Approval(crate::FileApproval),
}

impl Report {
    fn into_event(self) -> TurnEvent {
        match self {
            Self::Progress(text) => TurnEvent::Progress(text),
            Self::Approval(approval) => TurnEvent::Approval(approval),
        }
    }
}

/// A call with what it touches. A refused footprint means the call does not run: the model gets
/// the message as the call's result.
/// What early calls already produced, by call id (task 0468).
type Ready<I> = std::collections::HashMap<String, (ToolOutcome<I>, Duration)>;

type Scheduled<I> = (ParsedCall<I>, ToolCallRecord, Result<Footprint, String>);

/// What a call's [`CallReport`] says about it besides its outcome (task 0408).
struct CallMeta {
    key: CallKey,
    repairs: Vec<Repair>,
    renamed: Vec<String>,
    repeats_previous: bool,
}

impl CallMeta {
    fn of<I>(
        call: &ParsedCall<I>,
        record: &ToolCallRecord,
        key: CallKey,
        repeats: &mut RepeatedCalls,
    ) -> Self {
        let mut repairs = Vec::new();
        if call.repaired_json {
            repairs.push(Repair::Json);
        }
        let renamed = aliases_used(call.tool.as_ref(), &record.arguments);
        if !renamed.is_empty() {
            repairs.push(Repair::Alias);
        }
        Self {
            repeats_previous: repeats.follows_itself(&key),
            key,
            repairs,
            renamed,
        }
    }
}

/// The arguments the model spelled other than the tool declares them (an alias, or another
/// letter case); the tool then reads each as the declared one.
fn aliases_used<I>(tool: &dyn crate::AgentTool<I>, arguments: &Value) -> Vec<String> {
    let (Some(written), Ok(Value::Object(normalized))) = (
        arguments.as_object(),
        tool.normalize_arguments(arguments.clone()),
    ) else {
        return Vec::new();
    };
    written
        .keys()
        .filter(|name| !normalized.contains_key(*name))
        .cloned()
        .collect()
}

/// The footprint of `call` with its paths checked by the host's sandbox rules.
async fn checked_footprint<I>(
    ctx: &ToolContext<'_>,
    call: &ParsedCall<I>,
) -> Result<Footprint, String> {
    let footprint = call.tool.footprint(&call.args);
    let reads = checked_scope(ctx, footprint.reads).await?;
    let writes = checked_scope(ctx, footprint.writes).await?;
    // Checked once links are resolved, for every host.
    if let Scope::Paths(paths) = &writes
        && let Some(path) = paths.iter().find(|path| is_git_internal(path))
    {
        return Err(git_internal_refusal(path));
    }
    Ok(Footprint { reads, writes })
}

pub(crate) async fn checked_scope(ctx: &ToolContext<'_>, scope: Scope) -> Result<Scope, String> {
    let Scope::Paths(paths) = scope else {
        return Ok(scope);
    };
    let mut checked = Vec::with_capacity(paths.len());
    for path in paths {
        checked.push(match ctx.files {
            Some(files) => files.footprint_path(&path).await?,
            None => crate::footprint::normalize_footprint_path(&path)?,
        });
    }
    Ok(Scope::Paths(checked))
}

/// Runs the calls of one reply: consecutive calls whose footprints do not conflict together
/// (bounded), the others in reply order, results recorded in call order. A call that interrupts
/// ends the turn once its batch is done: the calls of the batch that ran keep their results,
/// later calls get the skipped message. `Some` when the turn ends.
async fn run_calls<H, I>(
    host: &mut H,
    ctx: &ToolContext<'_>,
    options: &TurnOptions,
    calls: Vec<ParsedCall<I>>,
    records: Vec<ToolCallRecord>,
    (on_event, repeats): (&mut (dyn FnMut(TurnEvent) + Send), &mut RepeatedCalls),
    ready: &mut Ready<I>,
) -> Option<TurnEnd<I>>
where
    H: TurnHost,
    I: Send + 'static,
{
    let mut scheduled: Vec<Scheduled<I>> = Vec::with_capacity(calls.len());
    for (call, record) in calls.into_iter().zip(records) {
        // Hooks come first, so a changed call is scheduled and checked as what it now is.
        let (call, refused) = before_hooks(options, call, on_event).await;
        let footprint = match refused {
            Some(refusal) => Err(refusal),
            None => checked_footprint(ctx, &call).await,
        };
        scheduled.push((call, record, footprint));
    }
    let mut pending = scheduled.into_iter().peekable();
    let mut stop: Option<(ToolCallRecord, I)> = None;
    while let Some(first) = pending.next() {
        if host.is_cancelled() {
            // The calls that never ran still need their results.
            for (_, record, _) in std::iter::once(first).chain(pending) {
                push_skipped(host, on_event, &record, crate::message::NOT_RUN_RESULT);
            }
            return Some(TurnEnd::Cancelled);
        }
        let key = RepeatedCalls::key(&first.0);
        if repeats.should_stop(&key) {
            let note = format!(
                "Stopped after repeated calls to {} returned the same result.",
                first.1.name
            );
            let (_, refused, _) = first;
            push_result(
                host,
                on_event,
                &refused,
                crate::message::NOT_RUN_RESULT,
                CallOutcome::RepeatLimit,
            );
            for (_, record, _) in pending {
                push_skipped(host, on_event, &record, crate::message::NOT_RUN_RESULT);
            }
            host.push_note(&note);
            on_event(TurnEvent::LoopStopped(note.clone()));
            return Some(TurnEnd::LoopStopped(note));
        }
        let mut metas = vec![CallMeta::of(&first.0, &first.1, key, repeats)];
        let mut prints: Vec<Footprint> = first.2.iter().cloned().collect();
        let mut batch = vec![first];
        // A refused call runs alone; so does one that may touch anything.
        if !prints.is_empty() {
            while let Some(next) = pending.next_if(|(call, record, footprint)| {
                let Ok(footprint) = footprint else {
                    return false;
                };
                if prints.iter().any(|taken| taken.conflicts_with(footprint)) {
                    return false;
                }
                let key = RepeatedCalls::key(call);
                if repeats.should_stop(&key) || metas.iter().any(|meta| meta.key == key) {
                    return false;
                }
                metas.push(CallMeta::of(call, record, key, repeats));
                prints.push(footprint.clone());
                true
            }) {
                batch.push(next);
            }
        }
        // Calls that started while the reply was written have their outcome already.
        let mut slots = Vec::with_capacity(batch.len());
        let mut to_run = Vec::with_capacity(batch.len());
        for item in batch {
            match ready.remove(&item.1.id).filter(|_| item.2.is_ok()) {
                Some((outcome, duration)) => slots.push(Some((outcome, item.1, duration))),
                None => {
                    slots.push(None);
                    to_run.push(item);
                }
            }
        }
        let mut ran = run_batch(ctx, options, to_run, on_event).await.into_iter();
        let outcomes: Vec<_> = slots
            .into_iter()
            .filter_map(|slot| slot.or_else(|| ran.next()))
            .collect();
        for ((outcome, record, duration), meta) in outcomes.into_iter().zip(metas) {
            match outcome {
                ToolOutcome::Output(ToolOutput {
                    step,
                    text,
                    changes,
                    kind,
                    edit_tier,
                    images,
                }) => {
                    on_event(TurnEvent::Step(step));
                    for change in changes {
                        on_event(TurnEvent::FileChanged(change));
                    }
                    let text = after_hooks(options, &record, text, on_event).await;
                    let mut result = result_for_model(options, &text);
                    if repeats.observe(meta.key, &text) {
                        result.push('\n');
                        result.push_str(REPEAT_WARNING);
                    }
                    if images.is_empty() {
                        host.push_result(&record, &result);
                    } else {
                        host.push_result_with_images(&record, &result, images);
                    }
                    on_event(TurnEvent::Call(CallReport {
                        call: record,
                        outcome: kind,
                        duration,
                        result_bytes: result.len(),
                        result,
                        edit_tier,
                        repairs: meta.repairs,
                        renamed: meta.renamed,
                        repeats_previous: meta.repeats_previous,
                    }));
                }
                ToolOutcome::Interrupt(interrupt) if stop.is_none() => {
                    on_event(TurnEvent::Call(CallReport {
                        call: record.clone(),
                        outcome: CallOutcome::Interrupted,
                        duration,
                        result: String::new(),
                        result_bytes: 0,
                        edit_tier: None,
                        repairs: meta.repairs,
                        renamed: meta.renamed,
                        repeats_previous: meta.repeats_previous,
                    }));
                    stop = Some((record, interrupt));
                }
                // Only one call stops the turn; a second one is skipped.
                ToolOutcome::Interrupt(_) => {
                    push_skipped(host, on_event, &record, &options.skipped_calls_message);
                }
            }
        }
        if let Some((call, interrupt)) = stop {
            for (_, record, _) in pending {
                push_skipped(host, on_event, &record, &options.skipped_calls_message);
            }
            return Some(TurnEnd::Interrupted { call, interrupt });
        }
    }
    None
}

/// Runs one batch of calls, at most [`TurnOptions::max_concurrent_calls`] at a time, and passes
/// on what they report while they run. Outcomes come back in call order.
async fn run_batch<I: Send + 'static>(
    ctx: &ToolContext<'_>,
    options: &TurnOptions,
    batch: Vec<Scheduled<I>>,
    on_event: &mut (dyn FnMut(TurnEvent) + Send),
) -> Vec<(ToolOutcome<I>, ToolCallRecord, Duration)> {
    let (sender, mut reports) = mpsc::unbounded::<Report>();
    let progress_sender = sender.clone();
    let report = move |text: String| {
        // The receiver outlives every call of the batch; a failed send has no one to tell.
        let _ = progress_sender.unbounded_send(Report::Progress(text));
    };
    let announce = move |approval: crate::FileApproval| {
        let _ = sender.unbounded_send(Report::Approval(approval));
    };
    let call_ctx = ToolContext {
        progress: Some(&report),
        approvals: Some(&announce),
        policy: options.policy.as_ref(),
        result_filter: options.filter_result.as_ref(),
        ..*ctx
    };
    let call_ctx = &call_ctx;
    let mut work = pin!(
        stream::iter(batch)
            .map(|(call, record, footprint)| async move {
                let started = std::time::Instant::now();
                let outcome = match footprint {
                    Ok(_) => run_permitted(call_ctx, options, call).await,
                    Err(refusal) => ToolOutcome::error_of(
                        CallOutcome::Denied,
                        format!("Could not run {}", record.name),
                        refusal,
                    ),
                };
                (outcome, record, started.elapsed())
            })
            .buffered(options.max_concurrent_calls.max(1))
            .collect::<Vec<_>>()
    );
    loop {
        match select(work.as_mut(), reports.next()).await {
            Either::Left((outcomes, _)) => {
                // Reports sent just before the batch finished still go out, in order.
                while let Ok(report) = reports.try_recv() {
                    on_event(report.into_event());
                }
                return outcomes;
            }
            Either::Right((Some(report), _)) => on_event(report.into_event()),
            Either::Right((None, rest)) => return rest.await,
        }
    }
}

/// Runs one call as the permission policy allows (task 0391): refused, approved, or after the
/// person's yes when the tool does not ask by itself.
async fn run_permitted<I: Send + 'static>(
    ctx: &ToolContext<'_>,
    options: &TurnOptions,
    call: ParsedCall<I>,
) -> ToolOutcome<I> {
    let Some(verdict) = verdict_of(options, ctx, &call) else {
        return call.tool.run(ctx, call.args).await;
    };
    let approved = match verdict {
        Verdict::Allow => true,
        Verdict::Ask if call.tool.asks_person() => false,
        Verdict::Ask => {
            let subjects = call.tool.subjects(&call.args);
            let request = PermissionRequest {
                tool: &call.name,
                subjects: &subjects,
                arguments: &call.args,
            };
            let allowed = match ctx.permission_gate {
                Some(gate) => gate.allow(ctx, request).await,
                None => false,
            };
            if !allowed {
                return ToolOutcome::error_of(
                    CallOutcome::Declined,
                    format!("Not allowed: {}", call.name),
                    format!(
                        "the person did not allow {}. Do not try again. Stop and wait for their \
                         next message.",
                        call.name
                    ),
                );
            }
            true
        }
        Verdict::Deny(reason) => {
            return ToolOutcome::error_of(
                CallOutcome::Denied,
                format!("Not allowed: {}", call.name),
                format!("{} is not allowed: {reason}. Do not try again.", call.name),
            );
        }
    };
    let ctx = ToolContext { approved, ..*ctx };
    call.tool.run(&ctx, call.args).await
}

/// What the permission policy says about `call` now; `None` without a policy.
fn verdict_of<I>(
    options: &TurnOptions,
    ctx: &ToolContext<'_>,
    call: &ParsedCall<I>,
) -> Option<Verdict> {
    let policy = options.policy.as_ref()?;
    let continued;
    let policy = match (options.after_plan_mode, ctx.plan) {
        (Some(mode), Some(board))
            if policy.mode == crate::policy::PermissionMode::Plan && board.is_approved() =>
        {
            continued = Policy {
                mode,
                ..policy.clone()
            };
            &continued
        }
        _ => policy,
    };
    let subjects = call.tool.subjects(&call.args);
    Some(policy.decide(CallFacts {
        tool: &call.name,
        class: call.tool.class(),
        effect: call.tool.effect(),
        subjects: &subjects,
        sandboxed: runs_sandboxed(ctx, call),
    }))
}

/// Whether `call` is an `exec` that asks for neither the network nor to leave the sandbox, and
/// that the host's runner finds harmless in it (task 0476).
fn runs_sandboxed<I>(ctx: &ToolContext<'_>, call: &ParsedCall<I>) -> bool {
    if call.name != "exec" {
        return false;
    }
    let flag = |name: &str| {
        call.args
            .get(name)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let Some(command) = call.args.get("command").and_then(Value::as_str) else {
        return false;
    };
    !flag("unsandboxed")
        && !flag("network")
        && !flag("background")
        && ctx
            .commands
            .is_some_and(|runner| runner.runs_harmless_in_sandbox(command.trim()))
}

/// A tool result as the model sees it: bounded, then filtered.
fn result_for_model(options: &TurnOptions, text: &str) -> String {
    let bounded: Cow<'_, str> = match options.max_result_bytes {
        Some(max) if text.len() > max => Cow::Owned(format!(
            "{}\n[The result was cut at {max} bytes.]",
            truncate_to_bytes(text, max)
        )),
        _ => Cow::Borrowed(text),
    };
    match &options.filter_result {
        Some(filter) => filter.apply(&bounded),
        None => bounded.into_owned(),
    }
}

mod early;
#[cfg(test)]
mod tests;

/// Why the wait for a reply woke up (task 0468).
enum Wake<R> {
    Reply(R),
    Message(early::EarlyMessage),
    Idle,
}

/// Draws the reply a host reports onto the turn's events: finished lines as they come, and the
/// notice that a failed call is asked again. In the text protocol it also tells the loop of each
/// complete `TOOL` line (task 0468).
struct LoopSink<'a> {
    streamer: &'a mut LineStreamer,
    on_event: &'a mut (dyn FnMut(TurnEvent) + Send),
    /// Where complete call lines go; `None` when nothing starts early.
    lines: Option<mpsc::UnboundedSender<early::EarlyMessage>>,
    /// Everything written so far.
    text: String,
    /// The start of the line being written.
    line_start: usize,
}

impl ReplySink for LoopSink<'_> {
    fn delta(&mut self, text: &str) {
        let on_event = &mut *self.on_event;
        self.streamer
            .push(text, &mut |line| on_event(TurnEvent::Line(line.to_owned())));
        let from = self.text.len();
        self.text.push_str(text);
        let Some(lines) = &self.lines else {
            return;
        };
        let mut scan = from;
        while let Some(found) = self.text[scan..].find('\n') {
            let end = scan + found + 1;
            let line = self.text[self.line_start..end].trim_end();
            if crate::message::is_call_line(line) {
                // The receiver lives as long as the reply; a failed send has no one to tell.
                let _ = lines.unbounded_send(early::EarlyMessage::Line {
                    text: line.to_owned(),
                    end,
                });
            }
            self.line_start = end;
            scan = end;
        }
    }

    fn retrying(&mut self, notice: RetryNotice) {
        if notice.restart {
            self.streamer.reset();
            self.text.clear();
            self.line_start = 0;
            if let Some(lines) = &self.lines {
                let _ = lines.unbounded_send(early::EarlyMessage::Restart);
            }
        }
        (self.on_event)(TurnEvent::Retrying {
            attempt: notice.attempt,
            reason: notice.reason,
            wait_ms: u64::try_from(notice.wait.as_millis()).unwrap_or(u64::MAX),
            restart: notice.restart,
        });
    }
}
