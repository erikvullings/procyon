//! The model side of a run: a [`TurnHost`] that holds the conversation and asks one endpoint
//! through `sendril-llm`, reading the reply as the harness wants it.

use crate::steer::{self, Live};
use crate::thinking::Thinking;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use sendril_agent::compact::{compact_turn, compact_when, needs_compaction};
use sendril_agent::{
    CompactReason, Compacted, FinishReason, ImageDescriber, ImagePart, Message, ModelReply,
    PlanBoard, Reasoning, ReplySink, RetryNotice, SideModel, SideModelError, TokenUsage,
    ToolCallRecord, ToolCalling, ToolSpec, TurnHost, estimate_tokens, fit_messages, render_text,
};
use sendril_llm::{
    ChatOutcome, LlmChatGeneration, LlmError, LlmImageAttachment, LlmProbeRequest,
    LlmProbeTransport, ReplyFormat, StreamPiece, ThinkingRequest, observe_retries, strip_reasoning,
};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::stop::Stop;

/// Why a model call failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ModelError {
    /// The transport failed after its retries.
    #[error("{}", describe(.0))]
    Llm(LlmError),
    /// The server refused the request as built.
    #[error("the server rejected the request")]
    Rejected,
    /// The reply held neither words, calls nor reasoning.
    #[error("the model returned nothing")]
    Empty,
}

/// What an [`LlmError`] means for the person.
fn describe(error: &LlmError) -> String {
    match error {
        LlmError::Authentication => {
            "the endpoint refused the credentials (is --api-key-env set?)".to_owned()
        }
        LlmError::ModelUnavailable => "the endpoint does not serve that model".to_owned(),
        LlmError::Transport => {
            "the endpoint could not be reached (is the server running, and is --base-url right?)"
                .to_owned()
        }
        other => other.to_string(),
    }
}

/// Where a model's retries and answers are reported while a call runs.
pub trait Notices: Send + Sync {
    /// The call failed and is asked again.
    fn retrying(&self, notice: &RetryNotice);
    /// The history was summarised: it had `before` messages and has `after`.
    fn compacted(&self, before: usize, after: usize);
    /// Making room in the conversation failed; the oldest steps are dropped instead.
    fn compaction_failed(&self, reason: &str);
    /// A line of what the model is reasoning.
    fn thinking(&self, line: &str) {
        let _ = line;
    }
}

/// Times one call is shortened and asked again after the endpoint refused it as too long.
const SHORTENINGS: usize = 3;

/// Messages (two exchanges) the conversation must grow by before a summary that saved nothing is
/// tried again.
const RETRY_AFTER_MESSAGES: usize = 4;

/// What the conversation may take, so a long run is summarised before the endpoint refuses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room {
    /// Bytes the conversation may take; a compaction starts at 80% of it.
    pub conversation_bytes: usize,
    /// Most bytes one summary call is given.
    pub side_input_bytes: usize,
}

/// The endpoint and model being asked, shared so that a chat can switch models.
#[derive(Debug, Clone)]
pub struct Endpoint(Arc<Mutex<Asked>>);

/// What an [`Endpoint`] asks now.
#[derive(Debug)]
struct Asked {
    request: LlmProbeRequest,
    /// The model's context window in tokens.
    window: u64,
}

impl Endpoint {
    /// `request`'s endpoint, whose model takes `window` tokens.
    pub fn new(request: LlmProbeRequest, window: u64) -> Self {
        Self(Arc::new(Mutex::new(Asked { request, window })))
    }

    fn state(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The request to build a call from.
    pub fn request(&self) -> LlmProbeRequest {
        self.state().request.clone()
    }

    /// The model's context window in tokens.
    pub fn window(&self) -> u64 {
        self.state().window
    }

    /// Asks `model` from now on.
    pub fn set_model(&self, model: &str) {
        model.clone_into(&mut self.state().request.model);
    }

    /// Sets the context window of the model now asked.
    pub fn set_window(&self, window: u64) {
        self.state().window = window;
    }
}

/// The model and the conversation of one run.
pub struct EndpointHost<T: LlmProbeTransport> {
    transport: Arc<T>,
    endpoint: Endpoint,
    system_prompt: String,
    tools: Vec<ToolSpec>,
    calling: ToolCalling,
    conversation: Vec<Message>,
    stop: Stop,
    notices: Arc<dyn Notices>,
    usage: Option<TokenUsage>,
    room: Option<Room>,
    compaction_failed: bool,
    /// Messages the conversation must have before a summary is tried again after one that
    /// saved nothing.
    retry_at: usize,
    /// The todo list, repeated after a compaction so that it is not summarised away.
    board: Option<Arc<PlanBoard>>,
    /// What the person types while the turn runs.
    live: Option<Arc<Live>>,
}

impl<T: LlmProbeTransport> EndpointHost<T> {
    /// A host that asks `request`'s endpoint through `transport`, starting from the person's
    /// `task`.
    pub fn new(
        transport: Arc<T>,
        endpoint: Endpoint,
        setup: Setup,
        task: &str,
        stop: Stop,
        notices: Arc<dyn Notices>,
    ) -> Self {
        Self {
            transport,
            endpoint,
            system_prompt: setup.system_prompt,
            tools: setup.tools,
            calling: setup.calling,
            conversation: vec![Message::User(task.to_owned())],
            stop,
            notices,
            usage: None,
            room: setup.room,
            compaction_failed: false,
            retry_at: 0,
            board: None,
            live: None,
        }
    }

    /// Gives the model what the person types meanwhile, before its next reply.
    pub fn listen(&mut self, live: Arc<Live>) {
        self.live = Some(live);
    }

    /// Keeps `board`'s todo list and approved plan in the conversation across compactions.
    pub fn remember(&mut self, board: Arc<PlanBoard>) {
        self.board = Some(board);
    }

    /// Goes on from `earlier`: it comes before the message the host was made with.
    pub fn resume(&mut self, earlier: Vec<Message>) {
        self.conversation.splice(0..0, earlier);
    }

    /// Forgets the conversation.
    pub fn clear(&mut self) {
        self.conversation.clear();
        self.usage = None;
        self.compaction_failed = false;
        self.retry_at = 0;
    }

    /// What sends the calls.
    pub fn transport(&self) -> Arc<T> {
        Arc::clone(&self.transport)
    }

    /// Gives the conversation another amount of room.
    pub fn set_room(&mut self, room: Room) {
        self.room = Some(room);
        self.retry_at = 0;
    }

    /// Replaces the older messages with a summary now, whether or not there is room left.
    /// `false` when there is nothing before the last message to summarise.
    pub async fn summarise(&mut self) -> Result<bool, SideModelError> {
        let Some(room) = self.room else {
            return Ok(false);
        };
        self.summarise_earlier(room, true).await
    }

    /// Replaces the older messages with a summary when `due` or when they take too much of `room`.
    async fn summarise_earlier(&mut self, room: Room, due: bool) -> Result<bool, SideModelError> {
        let request = self.endpoint.request();
        let token = self.stop.token();
        let side = EndpointSide::new(&*self.transport, &request, &token, room);
        let budget = room.conversation_bytes;
        let done = compact_when(&self.conversation, budget, due, &side, &|_| {}).await?;
        let Some(done) = done else {
            return Ok(false);
        };
        self.conversation.splice(..done.covered, [done.message()]);
        Ok(true)
    }

    /// Summarises what was said before the person's last message when the conversation is about to
    /// outgrow its room, so that it is not dropped later. Each turn tries anew.
    pub async fn make_room(&mut self) -> Option<Compacted> {
        self.compaction_failed = false;
        self.make_room_before_the_task().await
    }

    async fn make_room_before_the_task(&mut self) -> Option<Compacted> {
        let room = self.room.filter(|_| !self.compaction_failed)?;
        let task = self
            .conversation
            .iter()
            .rposition(|message| matches!(message, Message::User(_)))?;
        // A summary alone is as short as it gets.
        let earlier = self.conversation[..task]
            .iter()
            .any(|message| !matches!(message, Message::Note(_)));
        if !earlier || !needs_compaction(&self.conversation, room.conversation_bytes) {
            return None;
        }
        let tokens = |messages: &[Message]| estimate_tokens(&render_text(messages));
        let (before, messages) = (tokens(&self.conversation), self.conversation.len());
        match self.summarise_earlier(room, false).await {
            Ok(true) => {
                self.notices.compacted(messages, self.conversation.len());
                Some(Compacted {
                    before,
                    after: tokens(&self.conversation),
                })
            }
            Ok(false) => None,
            Err(error) => {
                self.compaction_failed = true;
                self.notices.compaction_failed(&error.0);
                None
            }
        }
    }

    /// The conversation as it stands.
    pub fn conversation(&self) -> &[Message] {
        &self.conversation
    }

    /// Gives every call a result, as an endpoint demands before the next message: a turn that
    /// stopped half way leaves some without.
    pub fn settle(&mut self) {
        self.conversation = fit_messages(&self.conversation, usize::MAX);
    }

    /// The person's next message, or their answer to a question.
    pub fn push_user(&mut self, text: String) {
        self.conversation.push(Message::User(text));
    }

    /// The conversation, cut down to the room it has when compaction could not (or did not yet)
    /// make it fit: the task and the newest step always stay.
    fn bounded(&self) -> Vec<Message> {
        match self.room {
            Some(room) if render_text(&self.conversation).len() > room.conversation_bytes => {
                fit_messages(&self.conversation, room.conversation_bytes)
            }
            _ => self.conversation.clone(),
        }
    }
}

impl<T: LlmProbeTransport> EndpointHost<T> {
    /// One call of the model with the conversation as it stands.
    async fn ask(&mut self, sink: &mut dyn ReplySink) -> Result<ChatOutcome, LlmError> {
        let generation = generation(
            &self.system_prompt,
            self.bounded(),
            &self.tools,
            self.calling,
        );
        let request = self.endpoint.request();
        let notices = Arc::clone(&self.notices);
        let observer: sendril_llm::RetryObserver =
            Arc::new(move |notice: RetryNotice| notices.retrying(&notice));
        let (notices, live) = (Arc::clone(&self.notices), self.live.clone());
        let mut thinking = Thinking::default();
        let mut show = |line: &str| notices.thinking(line);
        let mut on_piece = |piece: StreamPiece<'_>| {
            // What is shown says the reply is arriving; a call being written is not shown.
            if let Some(live) = &live
                && !matches!(piece, StreamPiece::ToolInput(_))
            {
                live.heard();
            }
            match piece {
                StreamPiece::ToolInput(_) => thinking.end(&mut show),
                StreamPiece::Reasoning(fragment) => thinking.push(fragment, &mut show),
                StreamPiece::Text(fragment) => {
                    thinking.end(&mut show);
                    sink.delta(fragment);
                }
            }
        };
        let outcome = observe_retries(
            observer,
            self.transport.generate_chat_pieces(
                &request,
                &generation,
                &self.stop.token(),
                &mut on_piece,
            ),
        )
        .await;
        thinking.end(&mut show);
        outcome
    }

    /// Halves the room after the endpoint refused a request as too long, since its window is
    /// smaller than was thought, and makes the conversation fit. False when nothing got shorter.
    async fn shorten(&mut self) -> Result<bool, ModelError> {
        let before = render_text(&self.bounded()).len();
        let Some(room) = self.room.as_mut() else {
            return Ok(false);
        };
        room.conversation_bytes = room.conversation_bytes.min(before) / 2;
        room.side_input_bytes /= 2;
        self.retry_at = 0;
        self.compact(CompactReason::Size).await?;
        Ok(render_text(&self.bounded()).len() < before)
    }
}

/// What the host is told once, before the run.
pub struct Setup {
    /// The system prompt, tools and skills included.
    pub system_prompt: String,
    /// The tool specs a native endpoint is sent.
    pub tools: Vec<ToolSpec>,
    /// How the endpoint calls tools.
    pub calling: ToolCalling,
    /// What the conversation may take; `None` lets it grow without bound.
    pub room: Option<Room>,
}

/// The request for `conversation` as the endpoint is sent it: native endpoints get structured
/// messages and the tool specs; for the text protocol the exchange after the task is folded into
/// the task's text, since a plain chat endpoint knows no tool messages.
pub fn generation(
    system_prompt: &str,
    conversation: Vec<Message>,
    tools: &[ToolSpec],
    calling: ToolCalling,
) -> LlmChatGeneration {
    let native = calling == ToolCalling::Native;
    // In one block of text a later message of the person must say whose it is.
    let labelled = |message: &Message| match message {
        Message::User(said) => Message::User(format!("User: {said}")),
        other => other.clone(),
    };
    let (first, rest) = match conversation.split_first() {
        Some((Message::User(task), rest)) => (task.clone(), rest.to_vec()),
        _ => (String::new(), conversation.clone()),
    };
    let (user_prompt, followups) = if native || rest.is_empty() {
        (first, rest)
    } else {
        let separator = if first.is_empty() { "" } else { "\n\n" };
        (
            format!(
                "{first}{separator}{}",
                render_text(&rest.iter().map(labelled).collect::<Vec<_>>())
            ),
            Vec::new(),
        )
    };
    LlmChatGeneration {
        tools: if native { tools.to_vec() } else { Vec::new() },
        system_prompt: system_prompt.to_owned(),
        user_prompt,
        followups,
        images: Vec::new(),
        maximum_tokens: None,
        context_window: None,
        temperature: None,
        reply: ReplyFormat::Text,
        thinking: ThinkingRequest::Background,
    }
}

/// The reply of one call and its token counts, or why there is none.
pub fn read_reply(outcome: ChatOutcome) -> Result<(ModelReply, Option<TokenUsage>), ModelError> {
    let ChatOutcome::Generated {
        text,
        calls,
        reasoning,
        finish,
        usage,
        ..
    } = outcome
    else {
        return Err(ModelError::Rejected);
    };
    let answer = reading(&text, &calls, reasoning.as_ref()).ok_or(ModelError::Empty)?;
    if answer.is_empty() && calls.is_empty() && finish == FinishReason::Length {
        return Err(ModelError::Llm(LlmError::ReplyCutOff));
    }
    Ok((
        ModelReply {
            text: answer,
            calls,
            reasoning,
            finish,
        },
        usage,
    ))
}

/// A reply as the loop should read it: a model that cannot stop reasoning (oMLX Muse-Glimmer
/// writes everything into `reasoning_content`) has its reasoning read as the reply, so the text
/// protocol still finds its calls. Returns `None` when there is nothing at all.
fn reading(
    text: &str,
    calls: &[sendril_agent::NativeCall],
    reasoning: Option<&Reasoning>,
) -> Option<String> {
    let answer = strip_reasoning(text);
    if !answer.is_empty() || !calls.is_empty() {
        return Some(answer);
    }
    reasoning
        .map(|reasoning| reasoning.text.trim())
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The endpoint's model, asked about an image in a call of its own.
pub struct Looker<T> {
    /// Sends the request.
    pub transport: Arc<T>,
    /// The endpoint and model.
    pub endpoint: Endpoint,
    /// Stops the call with the run.
    pub stop: Stop,
}

#[async_trait]
impl<T: LlmProbeTransport> ImageDescriber for Looker<T> {
    async fn describe(
        &self,
        system: &str,
        prompt: &str,
        image: &ImagePart,
    ) -> Result<String, String> {
        let mut generation = generation(
            system,
            vec![Message::User(prompt.to_owned())],
            &[],
            ToolCalling::Text,
        );
        generation.images = vec![LlmImageAttachment {
            media_type: image.media_type.clone(),
            data: image.data.clone(),
        }];
        let outcome = self
            .transport
            .generate_chat_streamed(
                &self.endpoint.request(),
                &generation,
                &self.stop.token(),
                &mut |_| {},
            )
            .await
            .map_err(|error| describe(&error))?;
        let (reply, _) = read_reply(outcome).map_err(|error| error.to_string())?;
        Ok(reply.text)
    }
}

/// The summary calls of a compaction: the same endpoint and model, a fresh context with no
/// history and no tools.
pub struct EndpointSide<'a, T> {
    transport: &'a T,
    request: &'a LlmProbeRequest,
    cancellation: &'a CancellationToken,
    input_bytes: usize,
    /// Summary calls made.
    calls: AtomicUsize,
}

impl<'a, T> EndpointSide<'a, T> {
    /// Calls of `request`'s model, each given at most what `room` says.
    pub fn new(
        transport: &'a T,
        request: &'a LlmProbeRequest,
        cancellation: &'a CancellationToken,
        room: Room,
    ) -> Self {
        Self {
            transport,
            request,
            cancellation,
            input_bytes: room.side_input_bytes,
            calls: AtomicUsize::new(0),
        }
    }
}

#[async_trait]
impl<T: LlmProbeTransport> SideModel for EndpointSide<'_, T> {
    fn input_bytes(&self) -> usize {
        self.input_bytes
    }

    async fn complete(&self, system: &str, prompt: &str) -> Result<String, SideModelError> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let generation = LlmChatGeneration {
            tools: Vec::new(),
            system_prompt: system.to_owned(),
            user_prompt: prompt.to_owned(),
            followups: Vec::new(),
            images: Vec::new(),
            maximum_tokens: None,
            context_window: None,
            temperature: None,
            reply: ReplyFormat::Text,
            thinking: ThinkingRequest::Background,
        };
        let outcome = self
            .transport
            .generate_chat_streamed(self.request, &generation, self.cancellation, &mut |_| {})
            .await
            .map_err(|error| SideModelError(describe(&error)))?;
        let ChatOutcome::Generated {
            text, reasoning, ..
        } = outcome
        else {
            return Err(SideModelError("the server rejected the request".to_owned()));
        };
        reading(&text, &[], reasoning.as_ref())
            .ok_or_else(|| SideModelError("the model wrote nothing".to_owned()))
    }
}

#[async_trait]
impl<T: LlmProbeTransport> TurnHost for EndpointHost<T> {
    type Error = ModelError;

    fn calling(&self) -> ToolCalling {
        self.calling
    }

    async fn generate(&mut self, sink: &mut dyn ReplySink) -> Result<ModelReply, ModelError> {
        let notes = self.live.as_ref().map(|live| live.for_lead());
        for note in notes.into_iter().flatten() {
            // Not a message of its own: the task stays the message the turn is about, which is the
            // one that is never cut.
            self.push_note(&steer::said(&note));
        }
        let mut shortened = 0;
        let outcome = loop {
            match self.ask(sink).await {
                Err(LlmError::ContextTooLong)
                    if shortened < SHORTENINGS && self.shorten().await? =>
                {
                    shortened += 1;
                }
                outcome => break outcome.map_err(ModelError::Llm)?,
            }
        };
        // What was only reasoning was not streamed: report it as the words it now is.
        let only_reasoning = matches!(
            &outcome,
            ChatOutcome::Generated { text, calls, .. }
                if text.trim().is_empty() && calls.is_empty()
        );
        let (reply, usage) = read_reply(outcome)?;
        self.usage = usage;
        if only_reasoning {
            sink.delta(&reply.text);
        }
        Ok(reply)
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.conversation.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning,
        });
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.conversation.push(Message::result(call, text));
    }

    fn push_result_with_images(
        &mut self,
        call: &ToolCallRecord,
        text: &str,
        images: Vec<ImagePart>,
    ) {
        let mut message = Message::result(call, text);
        if let Message::ToolResult { images: held, .. } = &mut message {
            *held = images;
        }
        self.conversation.push(message);
    }

    fn push_note(&mut self, text: &str) {
        self.conversation.push(Message::Note(text.to_owned()));
    }

    async fn compact(&mut self, reason: CompactReason) -> Result<Option<Compacted>, ModelError> {
        let Some(room) = self
            .room
            .filter(|_| !self.compaction_failed && self.conversation.len() >= self.retry_at)
        else {
            return Ok(None);
        };
        let request = self.endpoint.request();
        let token = self.stop.token();
        let side = EndpointSide::new(&*self.transport, &request, &token, room);
        let result = compact_turn(&self.conversation, room.conversation_bytes, reason, &side).await;
        if matches!(result, Ok(None)) && side.calls.load(Ordering::Relaxed) > 0 {
            // The summary saved nothing (the instructions crowd the window, not the history):
            // not worth a model call every round.
            self.retry_at = self.conversation.len() + RETRY_AFTER_MESSAGES;
        }
        let made = match result {
            Ok(Some(done)) => {
                let (compacted, before) = (done.compacted, self.conversation.len());
                done.apply(&mut self.conversation);
                self.notices.compacted(before, self.conversation.len());
                let kept = self.board.as_deref().map(PlanBoard::prompt_section);
                if let Some(kept) = kept.filter(|kept| !kept.is_empty()) {
                    self.conversation.push(Message::Note(kept));
                }
                Ok(Some(compacted))
            }
            Ok(None) => Ok(None),
            Err(error) => {
                self.compaction_failed = true;
                self.notices.compaction_failed(&error.0);
                Ok(None)
            }
        }?;
        // The turn itself is as short as it gets: what came before it is next.
        Ok(match self.make_room_before_the_task().await {
            Some(more) => Some(Compacted {
                before: made.map_or(more.before, |made| made.before),
                after: more.after,
            }),
            None => made,
        })
    }

    fn is_cancelled(&self) -> bool {
        self.stop.is_stopped()
    }

    fn take_usage(&mut self) -> Option<TokenUsage> {
        self.usage.take()
    }
}

#[cfg(test)]
mod tests {
    use sendril_agent::{NativeCall, TodoItem, TodoStatus};
    use serde_json::json;

    use super::*;
    use crate::testing::{Asked, Collect, Playback, Quiet, generated};

    fn host(
        calling: ToolCalling,
        outcomes: Vec<Result<ChatOutcome, LlmError>>,
    ) -> (EndpointHost<Playback>, Asked) {
        let asked: Asked = Arc::new(Mutex::new(Vec::new()));
        let request = crate::endpoint::request(
            &crate::config::Settings {
                base_url: "http://127.0.0.1:1".into(),
                model: "m".into(),
                api_key_env: None,
                protocol: Default::default(),
                native_tools: false,
                timeout: None,
                context_window: None,
                search_url: None,
                ..Default::default()
            },
            None,
        )
        .expect("request");
        let host = EndpointHost::new(
            Arc::new(Playback::new(outcomes, Arc::clone(&asked))),
            Endpoint::new(request, 32_768),
            Setup {
                system_prompt: "system".into(),
                tools: Vec::new(),
                calling,
                room: None,
            },
            "the task",
            Stop::default(),
            Arc::new(Quiet),
        );
        (host, asked)
    }

    #[tokio::test]
    async fn a_reply_that_is_only_reasoning_is_read_as_the_reply() {
        let (mut host, _) = host(
            ToolCalling::Text,
            vec![Ok(generated(
                "",
                Vec::new(),
                Some("TOOL {\"name\":\"list_dir\"}"),
            ))],
        );
        let mut sink = Collect::default();
        let reply = host.generate(&mut sink).await.expect("reply");
        assert_eq!(reply.text, "TOOL {\"name\":\"list_dir\"}");
        assert_eq!(sink.0, reply.text, "it is shown as the words it is");
    }

    /// A host whose conversation has `bytes` of room, with a model that answers and summarises.
    fn roomy(bytes: usize, summary: Result<&str, LlmError>) -> EndpointHost<Playback> {
        let (mut host, asked) = host(ToolCalling::Native, Vec::new());
        host.transport = Arc::new(Playback::new(Vec::new(), asked).with_summary(summary));
        host.room = Some(Room {
            conversation_bytes: bytes,
            side_input_bytes: 4096,
        });
        host
    }

    #[tokio::test]
    async fn earlier_turns_are_summarised_before_they_would_be_dropped() {
        let mut host = roomy(2000, Ok("Always answer in Dutch."));
        for _ in 0..4 {
            host.push_assistant(&"word ".repeat(80), &[], None);
            host.push_user("and then?".into());
        }
        let made = host.make_room().await.expect("a summary");
        assert!(made.after < made.before);
        let kept = render_text(&host.bounded());
        assert!(kept.contains("Always answer in Dutch."), "{kept}");
        assert!(kept.trim_end().ends_with("and then?"), "{kept}");
        assert_eq!(host.make_room().await, None, "once is enough");
    }

    #[tokio::test]
    async fn a_summary_that_failed_is_tried_again_in_the_next_turn() {
        let mut host = roomy(500, Err(LlmError::Transport));
        host.push_assistant(&"word ".repeat(120), &[], None);
        host.push_user("next".into());
        assert_eq!(host.make_room().await, None);
        assert!(host.compaction_failed);
        let asked = Asked::default();
        host.transport = Arc::new(Playback::new(Vec::new(), asked).with_summary(Ok("Short.")));
        assert!(host.make_room().await.is_some());
    }

    #[tokio::test]
    async fn a_typed_note_does_not_push_out_the_task() {
        let (mut host, _) = host(
            ToolCalling::Native,
            vec![Ok(generated("ok", Vec::new(), None))],
        );
        let live = Arc::new(Live::default());
        live.typed("mind the tests");
        host.listen(live);
        host.push_assistant(&"word ".repeat(100), &[], None);
        host.generate(&mut Collect::default()).await.expect("reply");
        let kept = render_text(&fit_messages(host.conversation(), 100));
        assert!(kept.starts_with("the task"), "{kept}");
        assert!(kept.contains("mind the tests"), "{kept}");
    }

    #[tokio::test]
    async fn what_the_model_thought_is_shown() {
        let call = NativeCall {
            id: "1".into(),
            name: "list_dir".into(),
            arguments: "{}".into(),
        };
        let (host, _) = host(
            ToolCalling::Native,
            vec![
                Ok(generated("", vec![call], Some("\nlook around first\n"))),
                Ok(generated("answer", Vec::new(), None)),
            ],
        );
        let thoughts = Arc::new(Thoughts::default());
        let mut host = EndpointHost {
            notices: Arc::clone(&thoughts) as Arc<dyn Notices>,
            ..host
        };
        for _ in 0..2 {
            host.generate(&mut Collect::default()).await.expect("reply");
        }
        assert_eq!(
            *thoughts.0.lock().expect("thoughts"),
            ["✻ Thinking", "  │ look around first", "✻ Thought for 1 s"]
        );
    }

    #[derive(Default)]
    struct Thoughts(Mutex<Vec<String>>);

    impl Notices for Thoughts {
        fn retrying(&self, _: &RetryNotice) {}

        fn compacted(&self, _: usize, _: usize) {}

        fn compaction_failed(&self, _: &str) {}

        fn thinking(&self, line: &str) {
            self.0.lock().expect("thoughts").push(line.to_owned());
        }
    }

    #[tokio::test]
    async fn native_calls_without_words_are_a_reply() {
        let call = NativeCall {
            id: "1".into(),
            name: "list_dir".into(),
            arguments: "{}".into(),
        };
        let (mut host, _) = host(
            ToolCalling::Native,
            vec![Ok(generated("", vec![call], Some("thinking")))],
        );
        let reply = host.generate(&mut Collect::default()).await.expect("reply");
        assert_eq!(reply.text, "");
        assert_eq!(reply.calls.len(), 1);
    }

    #[tokio::test]
    async fn nothing_at_all_is_an_error() {
        let (mut host, _) = host(ToolCalling::Text, vec![Ok(generated("", Vec::new(), None))]);
        assert_eq!(
            host.generate(&mut Collect::default()).await,
            Err(ModelError::Empty)
        );
    }

    #[tokio::test]
    async fn a_rejection_and_a_transport_failure_are_reported() {
        let (mut host, _) = host(
            ToolCalling::Text,
            vec![Ok(ChatOutcome::Rejected), Err(LlmError::Transport)],
        );
        assert_eq!(
            host.generate(&mut Collect::default()).await,
            Err(ModelError::Rejected)
        );
        let error = host.generate(&mut Collect::default()).await.unwrap_err();
        assert!(
            error.to_string().contains("could not be reached"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn the_text_protocol_folds_the_exchange_into_the_task_and_native_keeps_messages() {
        let call = ToolCallRecord {
            id: "c1".into(),
            name: "list_dir".into(),
            arguments: serde_json::json!({"path": "."}),
        };
        for (calling, folded) in [(ToolCalling::Text, true), (ToolCalling::Native, false)] {
            let (mut host, asked) = host(
                calling,
                vec![
                    Ok(generated("a", Vec::new(), None)),
                    Ok(generated("b", Vec::new(), None)),
                ],
            );
            host.generate(&mut Collect::default()).await.expect("first");
            host.push_assistant("looking", std::slice::from_ref(&call), None);
            host.push_result(&call, "a.txt");
            host.generate(&mut Collect::default())
                .await
                .expect("second");
            let asked = asked.lock().expect("asked");
            let second = &asked[1];
            assert_eq!(second.followups.is_empty(), folded, "{calling:?}");
            assert!(second.user_prompt.starts_with("the task"));
            assert_eq!(second.user_prompt.contains("a.txt"), folded);
        }
    }

    #[tokio::test]
    async fn the_token_counts_of_a_call_are_handed_over_once() {
        let outcome = ChatOutcome::Generated {
            text: "hi".into(),
            calls: Vec::new(),
            reasoning: None,
            finish: FinishReason::Stop,
            reasoning_seen: false,
            usage: Some(TokenUsage {
                input: 10,
                output: 2,
                cached: 0,
            }),
        };
        let (mut host, _) = host(ToolCalling::Text, vec![Ok(outcome)]);
        host.generate(&mut Collect::default()).await.expect("reply");
        assert_eq!(host.take_usage().map(|usage| usage.input), Some(10));
        assert!(host.take_usage().is_none());
    }

    /// A host with room for `bytes` of conversation, whose model summarises as `summary`.
    fn crowded(
        bytes: usize,
        summary: Result<&str, LlmError>,
        outcomes: Vec<Result<ChatOutcome, LlmError>>,
    ) -> (EndpointHost<Playback>, Asked, Arc<Failures>) {
        let asked: Asked = Arc::new(Mutex::new(Vec::new()));
        let failures = Arc::new(Failures::default());
        let settings = crate::config::Settings {
            base_url: "http://127.0.0.1:1".into(),
            model: "m".into(),
            api_key_env: None,
            protocol: Default::default(),
            native_tools: true,
            timeout: None,
            context_window: None,
            search_url: None,
            ..Default::default()
        };
        let host = EndpointHost::new(
            Arc::new(Playback::new(outcomes, Arc::clone(&asked)).with_summary(summary)),
            Endpoint::new(
                crate::endpoint::request(&settings, None).expect("request"),
                32_768,
            ),
            Setup {
                system_prompt: "system".into(),
                tools: Vec::new(),
                calling: ToolCalling::Native,
                room: Some(Room {
                    conversation_bytes: bytes,
                    side_input_bytes: 64 * 1024,
                }),
            },
            "the task",
            Stop::default(),
            Arc::clone(&failures) as Arc<dyn Notices>,
        );
        (host, asked, failures)
    }

    /// Remembers why compactions failed.
    #[derive(Default)]
    struct Failures(Mutex<Vec<String>>);

    impl Notices for Failures {
        fn retrying(&self, _: &RetryNotice) {}

        fn compacted(&self, _: usize, _: usize) {}

        fn compaction_failed(&self, reason: &str) {
            self.0.lock().expect("failures").push(reason.to_owned());
        }
    }

    /// `steps` read-file exchanges of about `size` bytes each, pushed into `host`.
    fn work(host: &mut EndpointHost<Playback>, steps: usize, size: usize) {
        for step in 0..steps {
            let call = ToolCallRecord {
                id: format!("c{step}"),
                name: "read_file".into(),
                arguments: json!({"path": format!("f{step}.txt")}),
            };
            host.push_assistant(
                &format!("reading {step}"),
                std::slice::from_ref(&call),
                None,
            );
            host.push_result(&call, &format!("{step} {}", "x".repeat(size)));
        }
    }

    #[tokio::test]
    async fn a_crowded_conversation_is_summarised_but_the_task_and_the_last_steps_stay() {
        let (mut host, _, failures) =
            crowded(10_000, Ok("Read f0..f5; nothing found."), Vec::new());
        work(&mut host, 8, 2_000);
        let before = host.conversation.clone();
        let done = host
            .compact(CompactReason::Size)
            .await
            .expect("no error")
            .expect("something was done");
        assert!(done.after < done.before);
        assert_eq!(host.conversation[0], Message::User("the task".into()));
        assert!(
            matches!(&host.conversation[1], Message::Note(note) if note.contains("Read f0..f5")),
            "{:?}",
            host.conversation[1]
        );
        assert_eq!(
            host.conversation[2..],
            before[before.len() - 4..],
            "the newest two steps with their results stay as they were"
        );
        assert!(failures.0.lock().expect("failures").is_empty());
    }

    #[tokio::test]
    async fn the_todo_list_outlives_a_compaction() {
        let (mut host, _, _) = crowded(10_000, Ok("Read some files."), Vec::new());
        let board = Arc::new(PlanBoard::new());
        board.set_todos(vec![TodoItem {
            content: "Check f9".into(),
            status: TodoStatus::Pending,
        }]);
        host.remember(Arc::clone(&board));
        work(&mut host, 8, 2_000);
        host.compact(CompactReason::Size)
            .await
            .expect("no error")
            .expect("compacted");
        assert!(matches!(
            host.conversation.last(),
            Some(Message::Note(note)) if note.contains("Check f9")
        ));
    }

    #[tokio::test]
    async fn a_conversation_with_room_is_left_alone_and_so_is_one_without_a_limit() {
        let (mut host, asked, _) = crowded(1_000_000, Ok("never asked"), Vec::new());
        work(&mut host, 8, 2_000);
        assert_eq!(host.compact(CompactReason::Size).await, Ok(None));
        assert!(asked.lock().expect("asked").is_empty(), "no summary call");
        // Without a limit a provider's count alone does not compact either.
        let (mut plain, _) = host_without_room();
        assert_eq!(
            plain
                .compact(CompactReason::Window { input: 1_000_000 })
                .await,
            Ok(None)
        );
    }

    fn host_without_room() -> (EndpointHost<Playback>, Asked) {
        host(ToolCalling::Native, Vec::new())
    }

    #[tokio::test]
    async fn the_providers_count_alone_makes_a_conversation_due() {
        let (mut host, _, _) = crowded(1_000_000, Ok("summary"), Vec::new());
        work(&mut host, 8, 200);
        let done = host
            .compact(CompactReason::Window { input: 9_000 })
            .await
            .expect("no error");
        assert!(done.is_some());
    }

    #[tokio::test]
    async fn a_failing_summary_is_reported_once_and_the_conversation_is_cut_down_instead() {
        let (mut host, asked, failures) = crowded(
            6_000,
            Err(LlmError::Transport),
            vec![Ok(generated("done", Vec::new(), None))],
        );
        work(&mut host, 8, 2_000);
        assert_eq!(host.compact(CompactReason::Size).await, Ok(None));
        assert_eq!(host.conversation.len(), 17, "left as it was");
        assert_eq!(host.compact(CompactReason::Size).await, Ok(None));
        let summary_calls = asked
            .lock()
            .expect("asked")
            .iter()
            .filter(|call| call.system_prompt.contains("earlier steps"))
            .count();
        assert_eq!(summary_calls, 1, "not tried again");
        assert_eq!(failures.0.lock().expect("failures").len(), 1);
        // The next request is bounded: the task and the newest step stay, the middle is left out.
        host.generate(&mut Collect::default()).await.expect("reply");
        let asked = asked.lock().expect("asked");
        let sent = asked.last().expect("a request");
        assert_eq!(sent.user_prompt, "the task");
        let size: usize = sent.followups.iter().map(Message::size).sum();
        assert!(size < 8_000, "{size}");
        assert!(
            format!("{:?}", sent.followups).contains("7 xxx"),
            "newest result kept"
        );
        assert!(
            !format!("{:?}", sent.followups).contains("\\\"0 xxx"),
            "oldest cut"
        );
    }

    #[tokio::test]
    async fn a_summary_that_saves_nothing_is_not_asked_for_every_round() {
        // The window is crowded by something else: the history is small.
        let (mut host, asked, _) = crowded(1_000_000, Ok(&"w".repeat(50_000)), Vec::new());
        work(&mut host, 4, 100);
        let due = CompactReason::Window { input: 9_000 };
        assert_eq!(host.compact(due).await, Ok(None));
        assert_eq!(host.compact(due).await, Ok(None));
        let calls = |asked: &Asked| {
            asked
                .lock()
                .expect("asked")
                .iter()
                .filter(|call| call.system_prompt.contains("earlier steps"))
                .count()
        };
        assert_eq!(calls(&asked), 1, "the second round did not ask again");
        work(&mut host, 2, 100);
        assert_eq!(host.compact(due).await, Ok(None));
        assert_eq!(
            calls(&asked),
            2,
            "after the conversation grew it is tried again"
        );
    }

    #[tokio::test]
    async fn a_request_refused_as_too_long_is_shortened_and_asked_again() {
        // Plain replies and notes leave nothing to summarise: the oldest are left out.
        let (mut host, asked) = host(
            ToolCalling::Text,
            vec![
                Err(LlmError::ContextTooLong),
                Ok(generated("done", Vec::new(), None)),
            ],
        );
        host.room = Some(Room {
            conversation_bytes: 1 << 20,
            side_input_bytes: 1 << 20,
        });
        for step in 0..6 {
            host.push_assistant(&format!("step {step} {}", "x".repeat(2000)), &[], None);
            host.push_note("note");
        }
        let reply = host.generate(&mut Collect::default()).await.expect("reply");
        assert_eq!(reply.text, "done");
        let asked = asked.lock().expect("asked");
        let (first, last) = (&asked[0], &asked[asked.len() - 1]);
        assert!(last.user_prompt.len() < first.user_prompt.len());
    }
}
