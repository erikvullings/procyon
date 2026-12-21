//! Talking to an endpoint without generating for the person: connection tests, model discovery
//! and limits, the native tool-calling probe, and image-endpoint requests.

use super::*;

/// How long after a probe that recorded nothing the next one may start.
pub(super) const TOOL_PROBE_RETRY: Duration = Duration::from_secs(10 * 60);

pub(super) fn test_result(
    profile: &LlmProfile,
    locality: EndpointLocality,
    started: Instant,
    category: Option<LlmTestErrorCategory>,
    model_available: Option<bool>,
    available_models: Option<Vec<String>>,
) -> LlmProfileTestResult {
    LlmProfileTestResult {
        profile_id: profile.id,
        provider: profile.preset,
        locality,
        success: category.is_none(),
        category,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        model_available,
        available_models,
        capabilities: profile.capabilities.clone(),
    }
}

pub(super) fn bounded_model_ids(models: Vec<String>) -> Vec<String> {
    let mut models = models
        .into_iter()
        .filter(|model| !model.trim().is_empty() && model.len() <= 512)
        .collect::<Vec<_>>();
    models.sort();
    models.dedup();
    models.truncate(256);
    models
}

impl LlmProfileService {
    pub async fn test(
        &self,
        id: Uuid,
        cancellation: &CancellationToken,
    ) -> Result<LlmProfileTestResult, LlmProfileError> {
        let profile = self.profile(id)?;
        let endpoint = normalize_endpoint(&profile.base_url)?;
        let started = Instant::now();
        let mut available_models = None;
        let outcome: Result<(Option<LlmTestErrorCategory>, Option<bool>), LlmProfileError> =
            async {
                self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
                let request = self.probe_request(&profile).await?;
                let discovered_models = if profile
                    .capabilities
                    .contains(&LlmApiCapability::ModelDiscovery)
                    && profile.preset != LlmPreset::AzureOpenAi
                {
                    self.transport
                        .discover_models(&request, cancellation)
                        .await?
                } else {
                    None
                };
                let model_available = discovered_models
                    .as_ref()
                    .map(|models| models.iter().any(|model| model == &profile.model));
                available_models = discovered_models.map(bounded_model_ids);
                if model_available == Some(false) {
                    return Ok((
                        Some(LlmTestErrorCategory::ModelUnavailable),
                        model_available,
                    ));
                }
                if request.ollama_generation_url.is_some() {
                    // Ollama is used through its native API everywhere else, so the test asks the
                    // same way; its OpenAI-compatible stream says nothing about that path.
                    let generation = LlmChatGeneration {
                        tools: Vec::new(),
                        system_prompt: TEST_PROMPT.to_owned(),
                        user_prompt: "OK?".to_owned(),
                        followups: Vec::new(),
                        images: Vec::new(),
                        maximum_tokens: Some(64),
                        context_window: None,
                        temperature: None,
                        reply: ReplyFormat::Text,
                        thinking: ThinkingRequest::default(),
                    };
                    match self
                        .transport
                        .generate_chat(&request, &generation, cancellation)
                        .await
                    {
                        // A reply that ran into the small cap still came from the model.
                        Ok(_) | Err(LlmError::ReplyCutOff) => {}
                        Err(error) => return Err(error.into()),
                    }
                    return Ok((None, model_available));
                }
                let response = self.transport.stream_chat(&request, cancellation).await?;
                validate_streaming_chat(&response.body)?;
                Ok((None, model_available))
            }
            .await;
        let (category, model_available) = match outcome {
            Ok(result) => result,
            Err(error) => (Some(error.category()), None),
        };
        let result = test_result(
            &profile,
            endpoint.locality,
            started,
            category,
            model_available,
            available_models,
        );
        tracing::info!(
            profile_id = %result.profile_id,
            provider = ?result.provider,
            category = ?result.category,
            duration_ms = result.duration_ms,
            success = result.success,
            "LLM profile test completed"
        );
        Ok(result)
    }

    /// Discovers bounded provider model identifiers without sending a chat prompt.
    pub async fn discover_models(
        &self,
        id: Uuid,
        cancellation: &CancellationToken,
    ) -> Result<Vec<String>, LlmProfileError> {
        let profile = self.profile(id)?;
        if !profile
            .capabilities
            .contains(&LlmApiCapability::ModelDiscovery)
            || profile.preset == LlmPreset::AzureOpenAi
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let endpoint = normalize_endpoint(&profile.base_url)?;
        self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
        let request = self.probe_request(&profile).await?;
        Ok(bounded_model_ids(
            self.transport
                .discover_models(&request, cancellation)
                .await?
                .unwrap_or_default(),
        ))
    }

    /// Discovers provider models from an unsaved draft without persisting a
    /// placeholder profile or credential.
    pub async fn discover_draft_models(
        &self,
        mut draft: LlmProfileDraft,
        cancellation: &CancellationToken,
    ) -> Result<Vec<String>, LlmProfileError> {
        if !draft
            .capabilities
            .contains(&LlmApiCapability::ModelDiscovery)
            || draft.preset == LlmPreset::AzureOpenAi
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let api_key = draft.api_key.take();
        let mut profile = profile_from_draft(Uuid::new_v4(), draft, None);
        profile.model = "__model_discovery__".to_owned();
        validate_profile(&profile)?;
        let endpoint = normalize_endpoint(&profile.base_url)?;
        self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
        let mut request = self.probe_request(&profile).await?;
        request.api_key = api_key.map(|key| {
            // Azure, Anthropic and Gemini take the bare key in their own header.
            if profile.preset == LlmPreset::AzureOpenAi
                || matches!(
                    profile.protocol,
                    fm_llm::WireProtocol::AnthropicMessages | fm_llm::WireProtocol::Gemini
                )
            {
                key
            } else {
                format!("Bearer {key}")
            }
        });
        Ok(bounded_model_ids(
            self.transport
                .discover_models(&request, cancellation)
                .await?
                .unwrap_or_default(),
        ))
    }

    /// Discovers limits for the selected model in an unsaved draft, without
    /// persisting values or sending prompts.
    pub async fn discover_draft_model_limits(
        &self,
        mut draft: LlmProfileDraft,
        cancellation: &CancellationToken,
    ) -> Result<LlmModelLimits, LlmProfileError> {
        let api_key = draft.api_key.take();
        let profile = profile_from_draft(Uuid::new_v4(), draft, None);
        validate_profile(&profile)?;
        if !profile
            .capabilities
            .contains(&LlmApiCapability::ModelDiscovery)
        {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let endpoint = normalize_endpoint(&profile.base_url)?;
        self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
        if profile.preset == LlmPreset::AzureOpenAi {
            return Ok(LlmModelLimits::default());
        }
        let mut request = self.probe_request(&profile).await?;
        request.api_key = api_key.map(|key| ["Bearer ", key.as_str()].concat());
        self.transport
            .discover_model_limits(&request, cancellation)
            .await
            .map(cap_model_limits)
            .map_err(LlmProfileError::from)
    }

    /// Finds out in the background whether `model` takes native tool calls, and saves the answer on
    /// the profile. Runs when an endpoint or model is new or changed, never blocks the caller, and
    /// asks again only after [`TOOL_PROBE_RETRY`] when the endpoint could not be reached or has not
    /// consented. Does nothing outside a Tokio runtime.
    pub(super) fn schedule_tool_probe(&self, id: Uuid, model: String) {
        // Tests call `probe_tool_calling` themselves: a background probe would race their fakes.
        if cfg!(test) {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        {
            let mut probing = self
                .probing
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let now = Instant::now();
            if probing
                .get(&(id, model.clone()))
                .is_some_and(|not_before| *not_before > now)
            {
                return;
            }
            // Held until the probe finishes; the retry time replaces it on failure.
            probing.insert((id, model.clone()), now + TOOL_PROBE_RETRY);
        }
        let service = self.clone();
        runtime.spawn(async move {
            let key = (id, model.clone());
            let recorded = service.probe_tool_calling(id, &model).await;
            let mut probing = service
                .probing
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if recorded {
                probing.remove(&key);
            } else {
                probing.insert(key, Instant::now() + TOOL_PROBE_RETRY);
            }
        });
    }

    /// Asks the model to call a harmless tool and records whether it did. Returns whether an answer
    /// was recorded: an unreachable endpoint, a missing consent or a rejected request record nothing.
    pub(super) async fn probe_tool_calling(&self, id: Uuid, model: &str) -> bool {
        let Ok(mut profile) = self.profile(id) else {
            return false;
        };
        profile.model = model.to_owned();
        let Ok(endpoint) = normalize_endpoint(&profile.base_url) else {
            return false;
        };
        if self
            .enforce_policy(&endpoint, profile.advanced.tls_policy)
            .is_err()
            || (endpoint.locality == EndpointLocality::Cloud
                && profile.consented_host.as_deref() != Some(endpoint.base_url.as_str()))
        {
            return false;
        }
        let Ok(request) = self.probe_request(&profile).await else {
            return false;
        };
        if request.ollama_generation_url.is_some() {
            // Ollama reports it per model, so nothing needs to be tried.
            return match self
                .transport
                .model_capabilities(&request, &CancellationToken::new())
                .await
            {
                Ok(capabilities) => {
                    self.record_tool_calling(id, model, &endpoint, capabilities.tools)
                }
                Err(_) => false,
            };
        }
        let probe = LlmChatGeneration {
            followups: Vec::new(),
            tools: vec![ToolSpec {
                name: "echo".into(),
                description: "Repeats the given text.".into(),
                schema: json!({
                    "type": "object",
                    "properties": {"text": {"type": "string"}},
                    "required": ["text"],
                }),
            }],
            system_prompt: "You are checking that tool calls work. Always answer by calling the \
                            echo tool."
                .to_owned(),
            user_prompt: "Call the echo tool with the text ping.".to_owned(),
            images: Vec::new(),
            // No cap: a model that reasons first must not be cut off before its call, which would
            // record the endpoint as unable to call tools.
            maximum_tokens: None,
            context_window: None,
            temperature: Some(0.0),
            reply: ReplyFormat::Text,
            thinking: crate::agent::llm_profiles::ThinkingRequest::Background,
        };
        let cancellation = CancellationToken::new();
        // A probe reports a failure; it does not wait one out.
        let outcome = fm_llm::without_retries(self.transport.generate_chat_streamed(
            &request,
            &probe,
            &cancellation,
            &mut |_: &str| {},
        ))
        .await;
        let supported = match outcome {
            // Native calls arrive as values (task 0463), not as lines of the text.
            Ok(ChatOutcome::Generated { calls, .. }) => {
                calls.iter().any(|call| call.name == "echo")
            }
            _ => return false,
        };
        self.record_tool_calling(id, model, &endpoint, supported)
    }

    /// Saves what the probe found, unless the endpoint changed while it ran.
    pub(super) fn record_tool_calling(
        &self,
        id: Uuid,
        model: &str,
        endpoint: &NormalizedEndpoint,
        supported: bool,
    ) -> bool {
        let Ok(mut document) = self.lock() else {
            return false;
        };
        let Some(stored) = document
            .profiles
            .iter_mut()
            .find(|candidate| candidate.id == id)
        else {
            return false;
        };
        // The endpoint changed while the probe ran: the answer is about another server.
        if normalize_endpoint(&stored.base_url).map(|current| current.base_url)
            != Ok(endpoint.base_url.clone())
        {
            return false;
        }
        stored.tool_calling = Some(ToolCallingProbe {
            model: model.to_owned(),
            supported,
        });
        let _ = self.persist(&document);
        true
    }

    pub(crate) async fn model_capabilities(
        &self,
        id: Uuid,
        cancellation: &CancellationToken,
    ) -> Result<LlmModelCapabilities, LlmProfileError> {
        let profile = self.profile(id)?;
        let endpoint = normalize_endpoint(&profile.base_url)?;
        self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
        let request = self.probe_request(&profile).await?;
        self.transport
            .model_capabilities(&request, cancellation)
            .await
            .map_err(LlmProfileError::from)
    }

    pub(crate) async fn summary_context_window(
        &self,
        id: Uuid,
        cancellation: &CancellationToken,
    ) -> Result<(u32, bool), LlmProfileError> {
        let profile = self.generation_profile(id)?;
        let endpoint = normalize_endpoint(&profile.base_url)?;
        self.enforce_policy(&endpoint, profile.advanced.tls_policy)?;
        if endpoint.locality == EndpointLocality::Cloud
            && profile.consented_host.as_deref() != Some(endpoint.base_url.as_str())
        {
            return Err(LlmProfileError::ConsentRequired(endpoint.host));
        }
        let request = self.probe_request(&profile).await?;
        let reported = self
            .transport
            .discover_model_limits(&request, cancellation)
            .await?
            .context_window;
        if profile.preset == LlmPreset::Ollama && reported.is_none() {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        Ok((
            reported.map_or(profile.advanced.context_window, |limit| {
                profile.advanced.context_window.min(limit)
            }),
            reported.is_some(),
        ))
    }

    pub(super) async fn probe_request(
        &self,
        profile: &LlmProfile,
    ) -> Result<LlmProbeRequest, LlmProfileError> {
        let endpoint = normalize_endpoint(&profile.base_url)?;
        let api_key = self.api_key_for(profile).await?;
        Ok(LlmProbeRequest {
            url: chat_completions_url(profile, &endpoint)?,
            ollama_generation_url: (profile.preset == LlmPreset::Ollama)
                .then(|| ollama_chat_url(&endpoint)),
            model: profile.model.clone(),
            api_key,
            api_key_header: api_key_header(profile),
            headers: profile.advanced.custom_headers.clone(),
            timeout: Duration::from_secs(profile.advanced.timeout_seconds),
            reasoning_switch: ReasoningSwitch::Plain,
            reasoning_effort: None,
            ollama_think: OllamaThink::Off,
            template_switch: None,
            protocol: profile.protocol,
        })
    }

    /// Where and how to reach the endpoint the image role points at (task 0325). Like
    /// [`Self::resolve_role`] it never prompts: a missing consent or a cloud endpoint without the
    /// role's cloud permission is reported for the caller to surface. The profile's chat timeout is
    /// raised to the floor image generation needs, because a batch takes far longer than a reply.
    pub async fn image_request(
        &self,
        role: LlmRole,
    ) -> Result<ImageEndpointRequest, LlmProfileError> {
        if role != LlmRole::Image {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let resolved = self.resolve_role(role)?;
        let profile = resolved.profile;
        let endpoint = normalize_endpoint(&profile.base_url)?;
        let api_key = self.api_key_for(&profile).await?;
        // Which contract the endpoint answers is what the profile says it answers; a profile saved
        // before the task API existed keeps using the OpenAI-style one.
        let api = if profile
            .capabilities
            .contains(&LlmApiCapability::DashscopeTasks)
        {
            if profile.preset == LlmPreset::AzureOpenAi {
                // Azure has no task API; the pairing would only produce a request nobody answers.
                return Err(LlmProfileError::InvalidConfiguration);
            }
            ImageApiStyle::DashscopeTasks {
                task_url_prefix: model_studio_prefix(&endpoint) + "/tasks",
            }
        } else {
            ImageApiStyle::OpenAiImages
        };
        let url = match &api {
            ImageApiStyle::OpenAiImages => images_url(&profile, &endpoint)?,
            ImageApiStyle::DashscopeTasks { .. } => {
                model_studio_prefix(&endpoint) + "/services/aigc/text2image/image-synthesis"
            }
        };
        Ok(ImageEndpointRequest {
            url,
            model: resolved.model,
            api_key,
            api_key_header: api_key_header(&profile),
            headers: profile.advanced.custom_headers.clone(),
            timeout: Duration::from_secs(
                profile
                    .advanced
                    .timeout_seconds
                    .max(crate::agent::image_generation::MIN_IMAGE_TIMEOUT_SECONDS),
            ),
            api,
        })
    }
}
