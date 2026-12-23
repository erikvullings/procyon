//! Test doubles shared by the modules: a model that plays back scripted replies.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use sendril_agent::{FinishReason, NativeCall, Reasoning, ReplySink, RetryNotice};
use sendril_llm::{
    ChatOutcome, LlmChatGeneration, LlmError, LlmModelLimits, LlmProbeRequest, LlmProbeResponse,
    LlmProbeTransport,
};
use tokio_util::sync::CancellationToken;

use crate::model::Notices;

/// What the scripted model was asked, in order.
pub type Asked = Arc<Mutex<Vec<LlmChatGeneration>>>;

/// A transport that answers each call with the next scripted outcome.
pub struct Playback {
    outcomes: Mutex<Vec<Result<ChatOutcome, LlmError>>>,
    asked: Asked,
    limits: LlmModelLimits,
    summary: Option<Result<String, LlmError>>,
    models: Models,
}

/// The models asked, in order.
pub type Models = Arc<Mutex<Vec<String>>>;

impl Playback {
    /// Plays `outcomes` back, one per call, and records the requests in `asked`.
    pub fn new(outcomes: Vec<Result<ChatOutcome, LlmError>>, asked: Asked) -> Self {
        Self {
            outcomes: Mutex::new(outcomes),
            asked,
            limits: LlmModelLimits::default(),
            summary: None,
            models: Arc::default(),
        }
    }

    /// Answers the calls that summarise earlier steps (no tools, the summary instructions)
    /// with `summary`, without using up a scripted outcome.
    pub fn with_summary(mut self, summary: Result<&str, LlmError>) -> Self {
        self.summary = Some(summary.map(str::to_owned));
        self
    }

    /// Notes the model of each call in `models`.
    pub fn with_models(mut self, models: Models) -> Self {
        self.models = models;
        self
    }

    /// What the endpoint says about the model's limits.
    pub fn with_limits(mut self, limits: LlmModelLimits) -> Self {
        self.limits = limits;
        self
    }
}

#[async_trait]
impl LlmProbeTransport for Playback {
    async fn discover_model_limits(
        &self,
        _: &LlmProbeRequest,
        _: &CancellationToken,
    ) -> Result<LlmModelLimits, LlmError> {
        Ok(self.limits)
    }

    async fn discover_models(
        &self,
        _: &LlmProbeRequest,
        _: &CancellationToken,
    ) -> Result<Option<Vec<String>>, LlmError> {
        Ok(None)
    }

    async fn stream_chat(
        &self,
        _: &LlmProbeRequest,
        _: &CancellationToken,
    ) -> Result<LlmProbeResponse, LlmError> {
        Err(LlmError::Transport)
    }

    async fn generate_chat(
        &self,
        _: &LlmProbeRequest,
        _: &LlmChatGeneration,
        _: &CancellationToken,
    ) -> Result<String, LlmError> {
        Err(LlmError::Transport)
    }

    async fn generate_chat_adaptive(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        _: &CancellationToken,
    ) -> Result<ChatOutcome, LlmError> {
        self.models
            .lock()
            .expect("models")
            .push(request.model.clone());
        self.asked.lock().expect("asked").push(generation.clone());
        if generation.tools.is_empty()
            && generation.system_prompt.to_lowercase().contains("summar")
            && let Some(summary) = &self.summary
        {
            return summary
                .clone()
                .map(|text| generated(&text, Vec::new(), None));
        }
        let mut outcomes = self.outcomes.lock().expect("outcomes");
        if outcomes.is_empty() {
            return Err(LlmError::Transport);
        }
        outcomes.remove(0)
    }
}

/// A model reply with words and calls.
pub fn generated(text: &str, calls: Vec<NativeCall>, reasoning: Option<&str>) -> ChatOutcome {
    ChatOutcome::Generated {
        text: text.to_owned(),
        calls,
        reasoning: reasoning.map(|text| Reasoning {
            text: text.to_owned(),
            provider_payload: None,
        }),
        finish: FinishReason::Stop,
        reasoning_seen: reasoning.is_some(),
        usage: None,
    }
}

/// A native call of `tool` with JSON `arguments`.
pub fn native_call(id: &str, tool: &str, arguments: serde_json::Value) -> NativeCall {
    NativeCall {
        id: id.to_owned(),
        name: tool.to_owned(),
        arguments: arguments.to_string(),
    }
}

/// Retry notices go nowhere.
pub struct Quiet;

impl Notices for Quiet {
    fn retrying(&self, _: &RetryNotice) {}

    fn compacted(&self, _: usize, _: usize) {}

    fn compaction_failed(&self, _: &str) {}
}

/// A sink that keeps the text it is given.
#[derive(Default)]
pub struct Collect(pub String);

impl ReplySink for Collect {
    fn delta(&mut self, text: &str) {
        self.0.push_str(text);
    }

    fn retrying(&mut self, _: RetryNotice) {}
}
