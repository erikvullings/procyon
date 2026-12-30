//! Generating with a profile or a role: bounding the request by the profile, trying thinking
//! variants in order, and retrying a model that is still loading.

use sendril_agent::{FinishReason, ModelReply, TokenUsage};

use super::*;

/// The tighter of two optional token caps; `None` when neither is set.
/// What a model that wrote only reasoning meant as its reply: the reasoning, when there is any.
pub(super) fn reasoning_as_reply(reasoning: Option<&sendril_agent::Reasoning>) -> Option<String> {
    reasoning
        .map(|reasoning| reasoning.text.trim())
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

pub(super) fn tightest(a: Option<u32>, b: Option<u32>) -> Option<u32> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// `generation` shaped for an endpoint: with native tool calling the tools and structured
/// follow-ups are sent as they are; otherwise the tools are left out and the tool exchanges are
/// read as text after the prompt.
pub(crate) fn shape_tools(generation: LlmChatGeneration, takes_native: bool) -> LlmChatGeneration {
    let native = takes_native && !generation.tools.is_empty();
    if native || generation.followups.is_empty() {
        return LlmChatGeneration {
            tools: if native { generation.tools } else { Vec::new() },
            ..generation
        };
    }
    let mut text = generation.user_prompt;
    if !text.is_empty() && !text.ends_with("\n\n") {
        text.push_str(if text.ends_with('\n') { "\n" } else { "\n\n" });
    }
    text.push_str(&render_text(&generation.followups));
    LlmChatGeneration {
        user_prompt: text,
        followups: Vec::new(),
        tools: Vec::new(),
        ..generation
    }
}

impl LlmProfileService {
    /// Generates bounded text through a saved profile after policy and consent checks.
    pub async fn generate(
        &self,
        id: Uuid,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<String, LlmProfileError> {
        self.generate_streamed(id, generation, cancellation, &mut |_| {})
            .await
    }

    /// The policy and consent checks of [`Self::generate`], without contacting the endpoint.
    pub(crate) fn authorize(&self, id: Uuid) -> Result<(), LlmProfileError> {
        let profile = self.profile(id)?;
        let endpoint = normalize_endpoint(&profile.base_url)?;
        self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
        if endpoint.locality == EndpointLocality::Cloud
            && profile.consented_host.as_deref() != Some(endpoint.base_url.as_str())
        {
            return Err(LlmProfileError::ConsentRequired(endpoint.host));
        }
        Ok(())
    }

    /// Like [`Self::generate`], but reports each fragment of the answer through `on_delta` as it
    /// arrives. Fragments are raw model output; reasoning is removed only from the final text.
    pub async fn generate_streamed(
        &self,
        id: Uuid,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String, LlmProfileError> {
        let profile = self.profile(id)?;
        let effort = generation.thinking.effort(ThinkingEffort::Auto);
        self.generate_profile_streamed(profile, generation, effort, cancellation, on_delta)
            .await
    }

    /// Like [`Self::generate_streamed`], but the endpoint and model come from a role assignment
    /// (task 0322). Never prompts: a cloud endpoint without consent is reported as
    /// [`LlmProfileError::ConsentRequired`].
    pub async fn generate_role_streamed(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String, LlmProfileError> {
        self.generate_role_counted(role, generation, cancellation, on_delta)
            .await
            .map(|(text, _)| text)
    }

    /// Like [`Self::generate_role_streamed`], with the token counts the endpoint reported
    /// (task 0398).
    pub async fn generate_role_counted(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(String, Option<TokenUsage>), LlmProfileError> {
        self.generate_role_reply(role, generation, cancellation, on_delta)
            .await
            .and_then(whole_text)
    }

    /// Like [`Self::generate_role_counted`], with the reply as the model gave it: words, native
    /// calls, reasoning and why it stopped (task 0463).
    pub async fn generate_role_reply(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(ModelReply, Option<TokenUsage>), LlmProfileError> {
        let resolved = self.resolve_role(role)?;
        let profile = LlmProfile {
            model: resolved.model,
            ..resolved.profile
        };
        if role == LlmRole::Chat
            && !generation.images.is_empty()
            && !profile.capabilities.contains(&LlmApiCapability::Vision)
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let effort = generation.thinking.effort(resolved.thinking);
        self.generate_profile_reply(profile, generation, effort, cancellation, on_delta)
            .await
    }

    pub(super) async fn generate_profile_streamed(
        &self,
        profile: LlmProfile,
        generation: LlmChatGeneration,
        effort: ThinkingEffort,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String, LlmProfileError> {
        self.generate_profile_counted(profile, generation, effort, cancellation, on_delta)
            .await
            .map(|(text, _)| text)
    }

    pub(super) async fn generate_profile_counted(
        &self,
        profile: LlmProfile,
        generation: LlmChatGeneration,
        effort: ThinkingEffort,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(String, Option<TokenUsage>), LlmProfileError> {
        self.generate_profile_reply(profile, generation, effort, cancellation, on_delta)
            .await
            .and_then(whole_text)
    }

    pub(super) async fn generate_profile_reply(
        &self,
        profile: LlmProfile,
        generation: LlmChatGeneration,
        effort: ThinkingEffort,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(ModelReply, Option<TokenUsage>), LlmProfileError> {
        let id = profile.id;
        let endpoint = normalize_endpoint(&profile.base_url)?;
        self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
        if endpoint.locality == EndpointLocality::Cloud
            && profile.consented_host.as_deref() != Some(endpoint.base_url.as_str())
        {
            return Err(LlmProfileError::ConsentRequired(endpoint.host));
        }
        let followup_bytes: usize = generation.followups.iter().map(Message::size).sum();
        if generation.system_prompt.is_empty()
            || (generation.user_prompt.is_empty() && generation.followups.is_empty())
            || generation.system_prompt.len() > 64 * 1024
            || generation.user_prompt.len() + followup_bytes > 1024 * 1024
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let request = self.probe_request(&profile).await?;
        if !generation.images.is_empty()
            && request.ollama_generation_url.is_none()
            && !profile.capabilities.contains(&LlmApiCapability::Vision)
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        // An endpoint without native tools reads the tool exchanges as text after the prompt.
        let generation = shape_tools(generation, profile.takes_native_tools());
        let bounded = LlmChatGeneration {
            maximum_tokens: tightest(
                generation.maximum_tokens,
                profile.advanced.maximum_answer_tokens,
            ),
            temperature: generation
                .temperature
                .map(|value| value.clamp(0.0, profile.advanced.temperature)),
            ..generation
        };
        let known = self
            .model_thinking(&profile, &endpoint, &request, cancellation)
            .await;
        // A known model is asked as its template expects; only an unknown one learns the switch.
        let learns_switch = supports_reasoning_switch(profile.preset)
            && effort.level().is_none()
            && known.is_none();
        let key = (id, profile.model.clone(), effort);
        let mut candidates =
            thinking_attempts_with(profile.thinking_endpoint(), known.as_ref(), effort);
        // The variant that worked for this model and effort before goes first (this session).
        if let Some(accepted) = self.accepted_thinking(&key)
            && let Some(position) = candidates.iter().position(|attempt| *attempt == accepted)
        {
            let accepted = candidates.remove(position);
            candidates.insert(0, accepted);
        }
        let request = if effort.level().is_some() {
            // A thinking model may stay silent for long between chunks.
            LlmProbeRequest {
                timeout: request.timeout.max(FIRST_REPLY_MIN_WAIT),
                ..request
            }
        } else {
            request
        };
        let emitted = AtomicBool::new(false);
        let mut report = |fragment: &str| {
            emitted.store(true, Ordering::Relaxed);
            on_delta(fragment);
        };
        let attempts = candidates.len();
        for (index, candidate) in candidates.into_iter().enumerate() {
            let attempt = request.with_thinking(candidate);
            let outcome = match self
                .transport
                .generate_chat_streamed(&attempt, &bounded, cancellation, &mut report)
                .await
            {
                // A model that is not loaded yet (local servers load it on first use, which can take
                // longer than the request timeout) is usually ready by now; one more attempt spares
                // the user from pressing the button twice. Only before any fragment was shown.
                Err(LlmError::Timeout)
                    if !cancellation.is_cancelled() && !emitted.load(Ordering::Relaxed) =>
                {
                    self.transport
                        .generate_chat_streamed(&attempt, &bounded, cancellation, &mut report)
                        .await?
                }
                other => other?,
            };
            let ChatOutcome::Generated {
                text,
                calls,
                reasoning,
                finish,
                reasoning_seen,
                usage,
            } = outcome
            else {
                continue;
            };
            let answer = strip_reasoning(&text);
            // A reply cut off before it wrote anything spent its limit reasoning.
            if answer.is_empty() && calls.is_empty() && finish == FinishReason::Length {
                return Err(LlmProfileError::ReplyCutOff);
            }
            // A reply of calls alone has no words.
            let mut answer = answer;
            if answer.is_empty() && calls.is_empty() {
                // Only reasoning came back: try the next, plainer way of asking.
                if index + 1 < attempts {
                    continue;
                }
                // A model that cannot stop reasoning writes everything there, its calls and
                // answer too; what it reasoned is better than failing the turn.
                match reasoning_as_reply(reasoning.as_ref()) {
                    Some(text) => answer = text,
                    None => return Err(LlmProfileError::MalformedResponse),
                }
            }

            if learns_switch {
                let learned = if reasoning_seen {
                    candidate.switch.after_ineffective()
                } else {
                    candidate.switch
                };
                self.remember_reasoning_switch(id, learned);
            } else if candidate.asks_anything() || effort != ThinkingEffort::Auto {
                self.remember_thinking(key.clone(), candidate);
            }
            return Ok((
                ModelReply {
                    text: answer,
                    calls,
                    reasoning,
                    finish,
                },
                usage,
            ));
        }
        Err(LlmProfileError::Transport)
    }
}

/// A reply as one text, for a caller that needs the whole answer: a reply that stopped at the
/// token limit is an error here. The agent loop reads it as a reply and asks the model to go on.
pub(crate) fn whole_text(
    (reply, usage): (ModelReply, Option<TokenUsage>),
) -> Result<(String, Option<TokenUsage>), LlmProfileError> {
    if reply.finish == FinishReason::Length {
        return Err(LlmProfileError::ReplyCutOff);
    }
    Ok((reply.into_text(), usage))
}
