//! Reaching a model without a saved role (task 0413): an endpoint named for one run, or one saved
//! profile used as it is. Neither assigns a role or writes a setting, so a scripted run cannot
//! change what the desktop app uses.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use sendril_agent::{FinishReason, ModelReply, TokenUsage};
use sendril_llm::{
    ChatOutcome, LlmChatGeneration, LlmProbeRequest, LlmProbeTransport, OllamaThink,
    ReasoningSwitch, strip_reasoning,
};
use tokio_util::sync::CancellationToken;

use super::generation::shape_tools;
use super::*;
use crate::agent::chat_generator::ChatGenerator;

/// An OpenAI-compatible chat endpoint named for one run. Nothing here is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointSettings {
    /// The endpoint's base URL (with or without a trailing `/v1`).
    pub base_url: String,
    /// The model to ask.
    pub model: String,
    /// The environment variable that holds the API key. Only the name is kept here; the key is
    /// read when the run starts, held in memory and never written anywhere.
    pub api_key_env: Option<String>,
    /// Whether the endpoint calls tools natively; otherwise tools travel in the text protocol.
    pub native_tools: bool,
    /// Whether the model looks at images.
    pub vision: bool,
    /// The model's context window in tokens, when the caller knows it.
    pub context_window: Option<u32>,
    /// How long the endpoint may stay silent.
    pub timeout: Duration,
}

/// Generates through one endpoint named by [`EndpointSettings`], for every role.
pub(crate) struct EndpointGenerator {
    vision: bool,
    transport: Arc<dyn LlmProbeTransport>,
    request: LlmProbeRequest,
    native_tools: bool,
    context_window: Option<u32>,
}

impl EndpointGenerator {
    /// A generator for `settings` that sends through `transport`.
    pub(crate) fn new(
        transport: Arc<dyn LlmProbeTransport>,
        settings: &EndpointSettings,
        api_key: Option<&str>,
    ) -> Result<Self, LlmProfileError> {
        if settings.model.trim().is_empty() {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let endpoint = normalize_endpoint(&settings.base_url)?;
        Ok(Self {
            transport,
            request: LlmProbeRequest {
                url: openai_chat_url(&endpoint),
                ollama_generation_url: None,
                model: settings.model.clone(),
                api_key: api_key.map(|key| format!("Bearer {key}")),
                api_key_header: "authorization",
                headers: BTreeMap::new(),
                timeout: settings.timeout,
                reasoning_switch: ReasoningSwitch::Plain,
                reasoning_effort: None,
                ollama_think: OllamaThink::Off,
                template_switch: None,
                protocol: sendril_llm::WireProtocol::default(),
            },
            native_tools: settings.native_tools,
            vision: settings.vision,
            context_window: settings.context_window,
        })
    }
}

#[async_trait]
impl ChatGenerator for EndpointGenerator {
    async fn accepts_images(&self, _role: LlmRole) -> Result<bool, LlmProfileError> {
        Ok(self.vision)
    }

    async fn native_tool_calling(&self, _role: LlmRole) -> bool {
        self.native_tools
    }

    async fn context_window(&self, _role: LlmRole) -> Option<u32> {
        self.context_window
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
            .and_then(super::generation::whole_text)
    }

    async fn generate_reply_for_role(
        &self,
        _role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(ModelReply, Option<TokenUsage>), LlmProfileError> {
        if generation.system_prompt.is_empty()
            || (generation.user_prompt.is_empty() && generation.followups.is_empty())
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let generation = shape_tools(generation, self.native_tools);
        match self
            .transport
            .generate_chat_streamed(&self.request, &generation, cancellation, on_delta)
            .await?
        {
            ChatOutcome::Generated {
                text,
                calls,
                reasoning,
                finish,
                usage,
                ..
            } => {
                let answer = strip_reasoning(&text);
                if answer.is_empty() && calls.is_empty() && finish == FinishReason::Length {
                    Err(LlmProfileError::ReplyCutOff)
                } else if answer.is_empty()
                    && calls.is_empty()
                    && super::generation::reasoning_as_reply(reasoning.as_ref()).is_none()
                {
                    Err(LlmProfileError::MalformedResponse)
                } else {
                    // A model that cannot stop reasoning writes its reply there; use it.
                    let answer = if answer.is_empty() && calls.is_empty() {
                        super::generation::reasoning_as_reply(reasoning.as_ref())
                            .unwrap_or_default()
                    } else {
                        answer
                    };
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
            }
            ChatOutcome::Rejected => Err(LlmProfileError::Transport),
        }
    }
}

/// Generates through one saved profile for every role, without assigning it to any.
pub(crate) struct ProfileGenerator<'a> {
    service: &'a LlmProfileService,
    profile: LlmProfile,
}

impl LlmProfileService {
    /// A generator that uses the saved profile named `wanted` (its name, ignoring case, or its id)
    /// as it is: consent, policy and credentials apply as for the roles, and no role changes.
    pub(crate) fn profile_generator(
        &self,
        wanted: &str,
    ) -> Result<ProfileGenerator<'_>, LlmProfileError> {
        let profile = self
            .lock()?
            .profiles
            .iter()
            .find(|profile| {
                profile.id.to_string() == wanted || profile.name.eq_ignore_ascii_case(wanted)
            })
            .cloned()
            .ok_or(LlmProfileError::NotFound)?;
        Ok(ProfileGenerator {
            service: self,
            profile,
        })
    }

    /// The names of the saved profiles, for a message that says what could have been chosen.
    pub(crate) fn profile_names(&self) -> Vec<String> {
        self.lock()
            .map(|document| {
                document
                    .profiles
                    .iter()
                    .map(|profile| profile.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[async_trait]
impl ChatGenerator for ProfileGenerator<'_> {
    async fn accepts_images(&self, _role: LlmRole) -> Result<bool, LlmProfileError> {
        Ok(self
            .profile
            .capabilities
            .contains(&LlmApiCapability::Vision))
    }

    async fn native_tool_calling(&self, _role: LlmRole) -> bool {
        self.profile.takes_native_tools()
    }

    async fn context_window(&self, _role: LlmRole) -> Option<u32> {
        Some(self.profile.advanced.context_window)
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
            .and_then(super::generation::whole_text)
    }

    async fn generate_reply_for_role(
        &self,
        _role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(ModelReply, Option<TokenUsage>), LlmProfileError> {
        let effort = generation.thinking.effort(ThinkingEffort::Auto);
        self.service
            .generate_profile_reply(
                self.profile.clone(),
                generation,
                effort,
                cancellation,
                on_delta,
            )
            .await
    }
}

#[cfg(test)]
mod tests;
