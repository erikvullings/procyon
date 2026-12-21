//! The one turn host of the agents (task 0473): what chat, terminal and headless runs share when
//! the loop asks the model for a reply. It owns the generation request (prompt splitting, images,
//! thinking effort), the usage of the last call and the cancellation token; the conversation
//! itself lives in a [`ConversationStore`], the only part that differs between hosts.

use async_trait::async_trait;
use fm_transport_dto::ChatFailureDto;
use sendril_agent::{
    CompactReason, Compacted, Message, ModelReply, Reasoning, ReplySink, TokenUsage,
    ToolCallRecord, ToolCalling, ToolSpec, TurnHost,
};
use sendril_llm::{LlmChatGeneration, LlmImageAttachment, ReplyFormat, ThinkingRequest};
use tokio_util::sync::CancellationToken;

use super::{chat_failure, generation_parts};
use crate::agent::chat_generator::ChatGenerator;
use crate::agent::llm_profiles::LlmRole;

/// Where one conversation is kept while a turn runs: the chat's saved messages plus this answer's
/// exchanges, or a terminal session.
pub(crate) trait ConversationStore: Send {
    /// The conversation as it is sent now: the newest messages that fit the model's window.
    fn messages(&self) -> Vec<Message>;
    /// Records the model's reply and the calls made from it.
    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    );
    /// Records the result of one call.
    fn push_result(&mut self, call: &ToolCallRecord, text: &str);
    /// Records a result with images (task 0472). A store that cannot keep them records the text.
    fn push_result_with_images(
        &mut self,
        call: &ToolCallRecord,
        text: &str,
        images: Vec<sendril_agent::ImagePart>,
    ) {
        let _ = images;
        self.push_result(call, text);
    }
    /// Records a message from the loop to the model.
    fn push_note(&mut self, text: &str);
    /// Whether the person stopped the request.
    fn is_cancelled(&self) -> bool;
    /// The whole conversation, not bounded for the prompt (task 0467).
    fn raw(&self) -> Vec<Message> {
        self.messages()
    }
    /// How many bytes of conversation the model's window allows (task 0467).
    fn budget(&self) -> usize {
        usize::MAX
    }
    /// Replaces everything after the message at index `after` of [`raw`](Self::raw), which had
    /// `expected_len` messages, with `tail`. `false` when the store cannot, or the conversation
    /// changed meanwhile.
    fn replace_tail(&mut self, after: usize, expected_len: usize, tail: Vec<Message>) -> bool {
        let _ = (after, expected_len, tail);
        false
    }
    /// Messages the person sent while the turn ran (task 0355); chat has none.
    fn take_steering(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// How the model is asked, the same for every call of a turn.
pub(crate) struct TurnSettings {
    /// The system prompt, tools intro included.
    pub(crate) system_prompt: String,
    /// How tools are offered, and the native specs.
    pub(crate) tools: (ToolCalling, Vec<ToolSpec>),
    /// The conversation's thinking effort.
    pub(crate) thinking: ThinkingRequest,
    /// Images sent with every call (the chat's attachments).
    pub(crate) images: Vec<LlmImageAttachment>,
}

/// The turn host of every agent: asks the chat role about the store's conversation.
pub(crate) struct AgentTurnHost<'a, G, S> {
    /// The conversation. Hosts read it back after the turn.
    pub(crate) store: S,
    generator: &'a G,
    settings: TurnSettings,
    /// Stops a model call in flight. A host that stops between calls only passes a fresh token.
    cancellation: CancellationToken,
    /// What the last call used, until the loop takes it (task 0398).
    usage: Option<TokenUsage>,
    /// Whether making room failed this turn; it is not tried again, and the prompt is bounded
    /// the way it was before (task 0467).
    compaction_failed: bool,
}

impl<'a, G, S> AgentTurnHost<'a, G, S> {
    /// A host that asks `generator` about `store` as `settings` say.
    pub(crate) fn new(
        generator: &'a G,
        store: S,
        settings: TurnSettings,
        cancellation: CancellationToken,
    ) -> Self {
        Self {
            generator,
            store,
            settings,
            cancellation,
            usage: None,
            compaction_failed: false,
        }
    }

    /// The settings, for a host that chooses images or thinking after building the turn.
    pub(crate) fn settings_mut(&mut self) -> &mut TurnSettings {
        &mut self.settings
    }
}

#[async_trait]
impl<G: ChatGenerator, S: ConversationStore> TurnHost for AgentTurnHost<'_, G, S> {
    type Error = ChatFailureDto;

    async fn generate(&mut self, sink: &mut dyn ReplySink) -> Result<ModelReply, ChatFailureDto> {
        let settings = &self.settings;
        let (user_prompt, followups) = generation_parts(self.store.messages(), settings.tools.0);
        // Retries (task 0464) are reported by the call as it waits; a channel carries them out to
        // this task, where the sink can show them while the wait goes on.
        let (notices, mut retries) = tokio::sync::mpsc::unbounded_channel();
        let observer: sendril_llm::RetryObserver = std::sync::Arc::new(move |notice| {
            let _ = notices.send(notice);
        });
        let shared = std::sync::Mutex::new(&mut *sink);
        let mut on_delta = |fragment: &str| {
            if let Ok(mut sink) = shared.lock() {
                sink.delta(fragment);
            }
        };
        let call = sendril_llm::observe_retries(
            observer,
            self.generator.generate_reply_for_role(
                LlmRole::Chat,
                LlmChatGeneration {
                    followups,
                    tools: settings.tools.1.clone(),
                    system_prompt: settings.system_prompt.clone(),
                    user_prompt,
                    // Each provider call sees the current message, including its images.
                    images: settings.images.clone(),
                    maximum_tokens: None,
                    context_window: None,
                    temperature: None,
                    reply: ReplyFormat::Text,
                    thinking: settings.thinking,
                },
                &self.cancellation,
                &mut on_delta,
            ),
        );
        tokio::pin!(call);
        let outcome = loop {
            tokio::select! {
                biased;
                notice = retries.recv() => {
                    if let (Some(notice), Ok(mut sink)) = (notice, shared.lock()) {
                        sink.retrying(notice);
                    }
                }
                outcome = &mut call => break outcome,
            }
        };
        // A notice sent just before the call ended still reaches the sink, in order.
        while let Ok(notice) = retries.try_recv() {
            if let Ok(mut sink) = shared.lock() {
                sink.retrying(notice);
            }
        }
        let (reply, usage) = outcome.map_err(chat_failure)?;
        self.usage = usage;
        Ok(reply)
    }

    async fn compact(
        &mut self,
        reason: CompactReason,
    ) -> Result<Option<Compacted>, ChatFailureDto> {
        if self.compaction_failed {
            return Ok(None);
        }
        let raw = self.store.raw();
        let budget = self.store.budget();
        let due = matches!(reason, CompactReason::Window { .. });
        if !due && !sendril_agent::compact::needs_compaction(&raw, budget) {
            return Ok(None);
        }
        let model = super::ModelSideCalls::new(self.generator, self.cancellation.clone()).await;
        let shrink = match sendril_agent::compact::shrink_turn(&raw, budget, due, &model).await {
            Ok(Some(shrink)) => shrink,
            Ok(None) => return Ok(None),
            Err(error) => {
                tracing::warn!(error = %error.0, "the turn could not be made smaller");
                self.compaction_failed = true;
                return Ok(None);
            }
        };
        let Some(pin) = raw
            .iter()
            .rposition(|message| matches!(message, Message::User(_)))
        else {
            return Ok(None);
        };
        if !self.store.replace_tail(pin, raw.len(), shrink.tail) {
            return Ok(None);
        }
        Ok(Some(Compacted {
            before: sendril_agent::estimate_tokens(&sendril_agent::render_text(&raw)),
            after: sendril_agent::estimate_tokens(&sendril_agent::render_text(&self.store.raw())),
        }))
    }

    fn calling(&self) -> ToolCalling {
        self.settings.tools.0
    }

    fn take_usage(&mut self) -> Option<TokenUsage> {
        self.usage.take()
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.store.push_assistant(text, calls, reasoning);
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.store.push_result(call, text);
    }

    fn push_result_with_images(
        &mut self,
        call: &ToolCallRecord,
        text: &str,
        images: Vec<sendril_agent::ImagePart>,
    ) {
        self.store.push_result_with_images(call, text, images);
    }

    fn push_note(&mut self, text: &str) {
        self.store.push_note(text);
    }

    fn is_cancelled(&self) -> bool {
        self.store.is_cancelled()
    }

    fn take_steering(&mut self) -> Vec<String> {
        self.store.take_steering()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sendril_agent::RetryNotice;

    use super::*;
    use crate::agent::llm_profiles::LlmProfileError;

    /// A model that fails once, waits, and answers: it reports the retry as the transport does.
    struct Flaky;

    #[async_trait]
    impl ChatGenerator for Flaky {
        async fn accepts_images(&self, _: LlmRole) -> Result<bool, LlmProfileError> {
            Ok(false)
        }
        async fn generate_for_role(
            &self,
            _: LlmRole,
            _: LlmChatGeneration,
            _: &CancellationToken,
            on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
        ) -> Result<String, LlmProfileError> {
            on_delta("Half an");
            sendril_llm::notify_retry(RetryNotice {
                attempt: 2,
                reason: "the reply stream broke".to_owned(),
                wait: Duration::from_millis(1),
                restart: true,
            });
            tokio::time::sleep(Duration::from_millis(5)).await;
            on_delta("All good.");
            Ok("All good.".to_owned())
        }
    }

    struct Store(Vec<Message>);

    impl ConversationStore for Store {
        fn messages(&self) -> Vec<Message> {
            self.0.clone()
        }
        fn push_assistant(&mut self, _: &str, _: &[ToolCallRecord], _: Option<Reasoning>) {}
        fn push_result(&mut self, _: &ToolCallRecord, _: &str) {}
        fn push_note(&mut self, _: &str) {}
        fn is_cancelled(&self) -> bool {
            false
        }
        fn budget(&self) -> usize {
            20_000
        }
        fn replace_tail(&mut self, after: usize, expected_len: usize, tail: Vec<Message>) -> bool {
            if self.0.len() != expected_len {
                return false;
            }
            self.0.truncate(after + 1);
            self.0.extend(tail);
            true
        }
    }

    #[derive(Default)]
    struct Log(Vec<String>);

    impl ReplySink for Log {
        fn delta(&mut self, text: &str) {
            self.0.push(format!("delta {text}"));
        }
        fn retrying(&mut self, notice: RetryNotice) {
            self.0.push(format!(
                "retry {} restart={}",
                notice.attempt, notice.restart
            ));
        }
    }

    #[tokio::test]
    async fn a_retry_of_the_model_call_reaches_the_sink_in_order() {
        let mut host = AgentTurnHost::new(
            &Flaky,
            Store(vec![Message::User("hi".to_owned())]),
            TurnSettings {
                system_prompt: "Answer.".to_owned(),
                tools: (ToolCalling::Text, Vec::new()),
                thinking: ThinkingRequest::Background,
                images: Vec::new(),
            },
            CancellationToken::new(),
        );
        let mut log = Log::default();
        let reply = host.generate(&mut log).await.unwrap();
        assert_eq!(reply.text, "All good.");
        assert_eq!(
            log.0,
            ["delta Half an", "retry 2 restart=true", "delta All good."]
        );
    }

    /// A model that writes a summary, or fails when asked to.
    struct Summariser {
        works: bool,
    }

    #[async_trait]
    impl ChatGenerator for Summariser {
        async fn accepts_images(&self, _: LlmRole) -> Result<bool, LlmProfileError> {
            Ok(false)
        }
        async fn generate_for_role(
            &self,
            _: LlmRole,
            _: LlmChatGeneration,
            _: &CancellationToken,
            _: &mut (dyn for<'a> FnMut(&'a str) + Send),
        ) -> Result<String, LlmProfileError> {
            if self.works {
                Ok("Commands run: read_file x8.".to_owned())
            } else {
                Err(LlmProfileError::Transport)
            }
        }
    }

    fn long_work() -> Vec<Message> {
        let mut messages = vec![Message::User("Read everything.".to_owned())];
        for n in 0..8 {
            let call = ToolCallRecord {
                id: format!("c{n}"),
                name: "read_file".into(),
                arguments: serde_json::json!({"path": format!("f{n}")}),
            };
            messages.push(Message::Assistant {
                text: format!("reading {n}"),
                calls: vec![call.clone()],
                reasoning: None,
            });
            messages.push(Message::result(&call, format!("{n}{}", "x".repeat(3000))));
        }
        messages
    }

    fn host_over<'a>(
        generator: &'a Summariser,
        messages: Vec<Message>,
    ) -> AgentTurnHost<'a, Summariser, Store> {
        AgentTurnHost::new(
            generator,
            Store(messages),
            TurnSettings {
                system_prompt: String::new(),
                tools: (ToolCalling::Text, Vec::new()),
                thinking: ThinkingRequest::Background,
                images: Vec::new(),
            },
            CancellationToken::new(),
        )
    }

    #[tokio::test]
    async fn the_host_makes_room_with_the_side_model_and_reports_it() {
        let generator = Summariser { works: true };
        let mut host = host_over(&generator, long_work());
        let done = host.compact(CompactReason::Size).await.unwrap().unwrap();
        assert!(done.after < done.before);
        let kept = host.store.raw();
        assert_eq!(kept[0], Message::User("Read everything.".to_owned()));
        assert!(matches!(&kept[1], Message::Note(note) if note.contains("read_file x8")));
        assert_eq!(kept.len(), 1 + 1 + 4);
    }

    #[tokio::test]
    async fn a_failing_side_model_leaves_the_conversation_and_is_not_asked_again() {
        let generator = Summariser { works: false };
        let mut host = host_over(&generator, long_work());
        assert_eq!(host.compact(CompactReason::Size).await.unwrap(), None);
        assert_eq!(host.store.raw().len(), long_work().len());
        assert!(host.compaction_failed);
        assert_eq!(host.compact(CompactReason::Size).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_short_conversation_needs_no_room() {
        let generator = Summariser { works: true };
        let mut host = host_over(&generator, vec![Message::User("hi".to_owned())]);
        assert_eq!(host.compact(CompactReason::Size).await.unwrap(), None);
    }
}
