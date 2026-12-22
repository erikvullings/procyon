//! Recording and replaying a whole agent session at the model-call seam (task 0414).
//!
//! The turn-level [`sendril_agent::cassette::Recorder`] only sees the main turn's `generate`. A real session also
//! reaches the model through [`ChatGenerator`] for `summarize_file`, sub-agents and compaction, so
//! these two adapters sit at that seam instead. Each exchange is keyed by the role and the request
//! that was actually sent (system prompt, tool list, messages); a replay hands back the recorded
//! reply of the first unused exchange that matches exactly, in any order, so tool calls that run
//! concurrently replay as deterministically as sequential ones. A request that matches nothing
//! fails loudly, with where it first differs from the closest recorded one.

use std::path::Path;
use std::sync::Mutex;

use async_trait::async_trait;
use sendril_agent::cassette::{Cassette, CassetteError, Exchange, RequestKey};
use sendril_agent::{Message, ModelReply, TokenUsage};
use sendril_llm::LlmChatGeneration;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::agent::chat_generator::ChatGenerator;
use crate::agent::llm_profiles::{LlmProfileError, LlmRole};

fn role_name(role: LlmRole) -> &'static str {
    match role {
        LlmRole::Chat => "chat",
        LlmRole::Embeddings => "embeddings",
        LlmRole::Image => "image",
        LlmRole::Vision => "vision",
    }
}

/// The tool list of a request as the cassette keeps it; `None` for a request without tools.
fn tools_of(generation: &LlmChatGeneration) -> Option<Value> {
    (!generation.tools.is_empty()).then(|| {
        Value::Array(
            generation
                .tools
                .iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "schema": tool.schema,
                    })
                })
                .collect(),
        )
    })
}

/// The conversation of a request: the first user message, then the follow-ups.
fn messages_of(generation: &LlmChatGeneration) -> Vec<Message> {
    let mut messages = Vec::with_capacity(generation.followups.len() + 1);
    if !generation.user_prompt.is_empty() {
        messages.push(Message::User(generation.user_prompt.clone()));
    }
    messages.extend(generation.followups.iter().cloned());
    messages
}

/// Records what `inner` is asked and answers, as a [`Cassette`].
pub(crate) struct RecordingGenerator<'a, G> {
    inner: &'a G,
    cassette: Mutex<Cassette>,
}

impl<'a, G: ChatGenerator> RecordingGenerator<'a, G> {
    /// Records the calls made through this generator to `inner`.
    pub(crate) fn new(inner: &'a G) -> Self {
        Self {
            inner,
            cassette: Mutex::new(Cassette::new("")),
        }
    }

    fn with_cassette<T>(&self, change: impl FnOnce(&mut Cassette) -> T) -> T {
        change(
            &mut self
                .cassette
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    /// The recording so far.
    pub(crate) fn cassette(&self) -> Cassette {
        self.with_cassette(|cassette| cassette.clone())
    }

    /// Writes the recording to `path`; nothing is written when it holds something secret.
    pub(crate) fn write(&self, path: &Path) -> Result<(), CassetteError> {
        self.cassette().write(path)
    }

    fn keep(
        &self,
        role: LlmRole,
        generation: &LlmChatGeneration,
        reply: &ModelReply,
        usage: Option<TokenUsage>,
    ) {
        let exchange = Exchange {
            role: Some(role_name(role).to_owned()),
            system_prompt: Some(generation.system_prompt.clone()),
            tools: tools_of(generation),
            usage,
            ..Exchange::of(messages_of(generation), reply)
        };
        self.with_cassette(|cassette| cassette.exchanges.push(exchange));
    }
}

#[async_trait]
impl<G: ChatGenerator> ChatGenerator for RecordingGenerator<'_, G> {
    async fn accepts_images(&self, role: LlmRole) -> Result<bool, LlmProfileError> {
        self.inner.accepts_images(role).await
    }

    async fn native_tool_calling(&self, role: LlmRole) -> bool {
        let native = self.inner.native_tool_calling(role).await;
        self.with_cassette(|cassette| cassette.native_tools = Some(native));
        native
    }

    async fn context_window(&self, role: LlmRole) -> Option<u32> {
        let window = self.inner.context_window(role).await;
        self.with_cassette(|cassette| cassette.context_window = window);
        window
    }

    async fn generate_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String, LlmProfileError> {
        self.generate_for_role_counted(role, generation, cancellation, on_delta)
            .await
            .map(|(text, _)| text)
    }

    async fn generate_for_role_counted(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(String, Option<TokenUsage>), LlmProfileError> {
        self.generate_reply_for_role(role, generation, cancellation, on_delta)
            .await
            .and_then(crate::agent::llm_profiles::whole_text)
    }

    async fn generate_reply_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(ModelReply, Option<TokenUsage>), LlmProfileError> {
        let (reply, usage) = self
            .inner
            .generate_reply_for_role(role, generation.clone(), cancellation, on_delta)
            .await?;
        self.keep(role, &generation, &reply, usage);
        Ok((reply, usage))
    }

    fn failure_detail(&self) -> Option<String> {
        self.inner.failure_detail()
    }
}

/// Answers from a [`Cassette`] and no model.
pub(crate) struct ReplayGenerator {
    cassette: Cassette,
    used: Mutex<Vec<bool>>,
    mismatch: Mutex<Option<String>>,
}

impl ReplayGenerator {
    /// Replays `cassette`.
    pub(crate) fn new(cassette: Cassette) -> Self {
        let used = Mutex::new(vec![false; cassette.exchanges.len()]);
        Self {
            cassette,
            used,
            mismatch: Mutex::new(None),
        }
    }

    /// Whether every recorded exchange was asked for.
    #[cfg(test)]
    pub(crate) fn is_finished(&self) -> bool {
        self.used
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .all(|used| *used)
    }

    fn answer(
        &self,
        role: LlmRole,
        generation: &LlmChatGeneration,
    ) -> Result<(ModelReply, Option<TokenUsage>), LlmProfileError> {
        let tools = tools_of(generation);
        let messages = messages_of(generation);
        let key = RequestKey {
            role: role_name(role),
            system_prompt: &generation.system_prompt,
            tools: tools.as_ref(),
            messages: &messages,
        };
        let mut used = self
            .used
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match self.cassette.find_call(&used, &key) {
            Ok(index) => {
                used[index] = true;
                let exchange = &self.cassette.exchanges[index];
                let native = self.cassette.native_tools == Some(true);
                Ok((
                    exchange.model_reply(self.cassette.version, native),
                    exchange.usage,
                ))
            }
            Err(detail) => {
                *self
                    .mismatch
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(detail);
                Err(LlmProfileError::Transport)
            }
        }
    }
}

#[async_trait]
impl ChatGenerator for ReplayGenerator {
    async fn accepts_images(&self, _: LlmRole) -> Result<bool, LlmProfileError> {
        Ok(false)
    }

    async fn native_tool_calling(&self, _: LlmRole) -> bool {
        self.cassette.native_tools.unwrap_or(false)
    }

    async fn context_window(&self, _: LlmRole) -> Option<u32> {
        self.cassette.context_window
    }

    async fn generate_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        _: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String, LlmProfileError> {
        let (reply, _) = self.answer(role, &generation)?;
        on_delta(&reply.text);
        Ok(reply.into_text())
    }

    async fn generate_for_role_counted(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        _: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(String, Option<TokenUsage>), LlmProfileError> {
        let (reply, usage) = self.answer(role, &generation)?;
        on_delta(&reply.text);
        Ok((reply.into_text(), usage))
    }

    async fn generate_reply_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        _: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(ModelReply, Option<TokenUsage>), LlmProfileError> {
        let (reply, usage) = self.answer(role, &generation)?;
        on_delta(&reply.text);
        Ok((reply, usage))
    }

    fn failure_detail(&self) -> Option<String> {
        self.mismatch
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}
