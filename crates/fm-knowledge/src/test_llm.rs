//! A test double for [`KnowledgeLlm`] that drives an [`LlmProbeTransport`] test double directly,
//! so knowledge tests keep their transport fakes without the application's profile service.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sendril_llm::{
    EndpointLocality, LlmChatGeneration, LlmProbeRequest, LlmProbeTransport, LlmProfileError,
    OllamaThink, ReasoningSwitch,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::llm_gateway::{GenerationProfile, KnowledgeLlm};

/// A configurable profile registered with a [`TransportLlm`].
pub(crate) struct TestProfile {
    pub(crate) name: &'static str,
    pub(crate) model: &'static str,
    pub(crate) ollama: bool,
    pub(crate) context_window: u32,
    pub(crate) maximum_answer_tokens: Option<u32>,
    pub(crate) redact_filenames: bool,
}

impl Default for TestProfile {
    fn default() -> Self {
        Self {
            name: "Test profile",
            model: "answer-model",
            ollama: false,
            context_window: 32_768,
            maximum_answer_tokens: None,
            redact_filenames: false,
        }
    }
}

/// Resolves profiles from an in-memory table and generates through a transport double.
pub(crate) struct TransportLlm {
    transport: Arc<dyn LlmProbeTransport>,
    profiles: Mutex<HashMap<Uuid, (GenerationProfile, u32)>>,
}

impl TransportLlm {
    pub(crate) fn new(transport: Arc<dyn LlmProbeTransport>) -> Self {
        Self {
            transport,
            profiles: Mutex::new(HashMap::new()),
        }
    }

    /// Registers a profile and returns what knowledge code sees of it.
    pub(crate) fn add(&self, profile: TestProfile) -> GenerationProfile {
        let generation = GenerationProfile {
            id: Uuid::new_v4(),
            name: profile.name.to_owned(),
            model: profile.model.to_owned(),
            ollama: profile.ollama,
            maximum_answer_tokens: profile.maximum_answer_tokens,
            temperature: 0.2,
            locality: EndpointLocality::Loopback,
            endpoint: "http://127.0.0.1:1".into(),
            redact_filenames: profile.redact_filenames,
        };
        self.profiles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(generation.id, (generation.clone(), profile.context_window));
        generation
    }

    fn lookup(&self, id: Uuid) -> Result<(GenerationProfile, u32), LlmProfileError> {
        self.profiles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&id)
            .cloned()
            .ok_or(LlmProfileError::NotFound)
    }

    fn request(profile: &GenerationProfile) -> LlmProbeRequest {
        LlmProbeRequest {
            url: "http://localhost/v1/chat/completions".to_owned(),
            ollama_generation_url: profile
                .ollama
                .then(|| "http://localhost:11434/api/chat".to_owned()),
            model: profile.model.clone(),
            api_key: None,
            api_key_header: "authorization",
            headers: BTreeMap::new(),
            timeout: Duration::from_secs(30),
            reasoning_switch: ReasoningSwitch::Plain,
            reasoning_effort: None,
            ollama_think: OllamaThink::Off,
            template_switch: None,
            protocol: sendril_llm::WireProtocol::default(),
        }
    }
}

#[async_trait]
impl KnowledgeLlm for TransportLlm {
    fn generation_profile(&self, id: Uuid) -> Result<GenerationProfile, LlmProfileError> {
        self.lookup(id).map(|(profile, _)| profile)
    }

    async fn summary_context_window(
        &self,
        id: Uuid,
        cancellation: &CancellationToken,
    ) -> Result<(u32, bool), LlmProfileError> {
        let (profile, context_window) = self.lookup(id)?;
        let reported = self
            .transport
            .discover_model_limits(&Self::request(&profile), cancellation)
            .await?
            .context_window;
        if profile.ollama && reported.is_none() {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        Ok((
            reported.map_or(context_window, |limit| context_window.min(limit)),
            reported.is_some(),
        ))
    }

    async fn supports_vision(&self, id: Uuid, cancellation: &CancellationToken) -> bool {
        let Ok((profile, _)) = self.lookup(id) else {
            return false;
        };
        self.transport
            .model_capabilities(&Self::request(&profile), cancellation)
            .await
            .map(|capabilities| capabilities.vision)
            .unwrap_or(false)
    }

    async fn generate(
        &self,
        id: Uuid,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<String, LlmProfileError> {
        let (profile, _) = self.lookup(id)?;
        Ok(self
            .transport
            .generate_chat(&Self::request(&profile), &generation, cancellation)
            .await?)
    }
}
