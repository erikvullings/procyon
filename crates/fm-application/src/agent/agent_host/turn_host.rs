//! The one turn host of the agents (task 0473): what chat, terminal and headless runs share when
//! the loop asks the model for a reply. It owns the generation request (prompt splitting, images,
//! thinking effort), the usage of the last call and the cancellation token; the conversation
//! itself lives in a [`ConversationStore`], the only part that differs between hosts.

use async_trait::async_trait;
use fm_agent::{
    Message, ModelReply, Reasoning, TokenUsage, ToolCallRecord, ToolCalling, ToolSpec, TurnHost,
};
use fm_llm::{LlmChatGeneration, LlmImageAttachment, ReplyFormat, ThinkingRequest};
use fm_transport_dto::ChatFailureDto;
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
    /// Records a message from the loop to the model.
    fn push_note(&mut self, text: &str);
    /// Whether the person stopped the request.
    fn is_cancelled(&self) -> bool;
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

    async fn generate(
        &mut self,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<ModelReply, ChatFailureDto> {
        let settings = &self.settings;
        let (user_prompt, followups) = generation_parts(self.store.messages(), settings.tools.0);
        let (reply, usage) = self
            .generator
            .generate_reply_for_role(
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
                on_delta,
            )
            .await
            .map_err(chat_failure)?;
        self.usage = usage;
        Ok(reply)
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
