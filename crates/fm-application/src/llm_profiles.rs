//! Named OpenAI-compatible generation profiles (task 0184).
//!
//! Profiles are an application capability, not VFS connections. Durable JSON
//! stores only opaque credential references; secret values stay behind
//! [`CredentialStore`] and are resolved only for a bounded request.
//!
//! Requests, the HTTP transport and thinking negotiation are `fm-llm`'s (task 0377); this module
//! owns the saved profiles and what decides whether and how one may be used. The data model and
//! [`LlmProfileService`]'s construction live here; the rest is split by concern, re-exported flat:
//!
//! | Module | Contents |
//! | --- | --- |
//! | `store` | Persisted document and migrations, profile CRUD, credentials |
//! | `roles` | Role bindings (chat, embeddings, image, ...) and cloud consent |
//! | `endpoint` | Host policy, endpoint normalisation and request URLs |
//! | `probe` | Connection tests, model discovery, limits, tool-calling probe, image requests |
//! | `generation` | Generating with a profile or role, with thinking attempts and retries |
//! | `thinking` | Per-session and learned thinking variants, chat-template lookups |
//! | `mapping` | DTO conversions |
//! | `discovery` | First-run detection of local servers |

#![allow(missing_docs)]

mod discovery;
mod endpoint;
mod generation;
mod mapping;
mod probe;
mod roles;
mod store;
#[cfg(test)]
mod tests;
mod thinking;

pub use self::endpoint::*;
pub(crate) use self::mapping::*;
use self::probe::*;
pub use self::roles::*;
use self::store::*;
pub use self::thinking::*;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fm_agent::{Message, ToolSpec, render_text};
use fm_credentials::{CredentialRef, CredentialStore, SecretMaterial, StoreCredentialRequest};
use fm_settings::{SettingsStore, VersionedDocument};
use fm_transport_dto::{
    LlmAdvancedSettingsDto, LlmApiCapabilityDto, LlmEndpointLocalityDto, LlmModelLimitsDto,
    LlmPresetDto, LlmProfileDto, LlmProfileExportDto, LlmProfilePresetDto, LlmProfileTestResultDto,
    LlmRoleAssignmentDto, LlmRoleDto, LlmRolesDto, LlmTestErrorCategoryDto, LlmTlsPolicyDto,
    OrphanLlmCredentialDispositionDto, SaveLlmProfileRequestDto, SaveLlmRoleRequestDto,
    ThinkingEffortDto,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use tokio_util::sync::CancellationToken;
use url::{Host, Url};
use uuid::Uuid;

use fm_llm::{
    ChatOutcome, FIRST_REPLY_MIN_WAIT, LlmChatGeneration, LlmError, LlmModelCapabilities,
    LlmModelLimits, LlmPreset, LlmProbeRequest, LlmProbeTransport, MAX_GENERATION_CONTEXT_WINDOW,
    OllamaThink, ReasoningSwitch, ReplyFormat, TEST_PROMPT, ThinkingAttempt, ThinkingEffort,
    ThinkingEndpoint, ThinkingRequest, cap_model_limits, strip_reasoning,
    supports_reasoning_switch, thinking_attempts_with, validate_streaming_chat,
};

use crate::image_generation_transport::{ImageApiStyle, ImageEndpointRequest};

const PROFILE_SCHEMA_VERSION: u32 = 6;
/// The answer cap every profile had by default before schema 6.
const LEGACY_DEFAULT_ANSWER_TOKENS: u64 = 1_024;
const ALLOWED_CUSTOM_HEADERS: &[&str] =
    &["openai-organization", "openai-project", "x-request-source"];

/// Protocol capability advertised by a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LlmApiCapability {
    ChatCompletions,
    Responses,
    ModelDiscovery,
    /// Answers `POST {base}/v1/images/generations` with base64 images in one reply.
    ImageGenerations,
    /// Answers Model Studio's async text-to-image task API (`qwen-image`, `wan*`).
    DashscopeTasks,
    /// The model reads images sent in chat messages. Set by the person; providers do not disclose it
    /// reliably, so the endpoint is never sent image bytes without it.
    Vision,
}

/// Network locality visible wherever a profile is selected. `Loopback` is the local class: the
/// loopback interface or a private LAN address. Everything else, including host names, is `Cloud`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndpointLocality {
    Loopback,
    Cloud,
}

/// TLS constraints. Disabling certificate validation is deliberately absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LlmTlsPolicy {
    #[default]
    RequireValidCertificate,
    RequireHttps,
}

/// Conservative generation and transport settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmAdvancedSettings {
    pub context_window: u32,
    /// A cap on each answer's tokens, only when the person sets one (for cost, say). `None`, the
    /// default, sends no cap: a capped answer is cut off and fails, which costs more than it saves.
    #[serde(default)]
    pub maximum_answer_tokens: Option<u32>,
    pub temperature: f32,
    pub timeout_seconds: u64,
    pub tls_policy: LlmTlsPolicy,
    pub custom_headers: BTreeMap<String, String>,
}

impl Default for LlmAdvancedSettings {
    fn default() -> Self {
        Self {
            context_window: 8_192,
            maximum_answer_tokens: None,
            temperature: 0.2,
            timeout_seconds: 30,
            tls_policy: LlmTlsPolicy::RequireValidCertificate,
            custom_headers: BTreeMap::new(),
        }
    }
}

/// Reusable, non-secret generation endpoint profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProfile {
    pub id: Uuid,
    pub name: String,
    pub preset: LlmPreset,
    pub base_url: String,
    pub deployment: Option<String>,
    pub api_version: Option<String>,
    pub model: String,
    pub credential_ref: Option<CredentialRef>,
    pub advanced: LlmAdvancedSettings,
    pub capabilities: BTreeSet<LlmApiCapability>,
    /// Historical field name; stores the exact normalized endpoint in schema 4.
    pub consented_host: Option<String>,
    pub redact_filenames: bool,
    /// The thinking-off variant this server and model accepted last time (learned, not user-set).
    #[serde(default)]
    pub reasoning_switch: Option<ReasoningSwitch>,
    /// Whether the model takes native tool calls, found by a background probe after the endpoint or
    /// model changed (learned, not user-set). `None` until the probe has answered.
    #[serde(default)]
    pub tool_calling: Option<ToolCallingProbe>,
}

/// What the tool-calling probe found for one model of an endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallingProbe {
    /// The model the probe asked; a role may use another model than the profile's.
    pub model: String,
    /// Whether the model answered the probe with a tool call.
    pub supported: bool,
}

impl LlmProfile {
    /// What thinking negotiation needs to know about this profile's endpoint.
    #[must_use]
    pub fn thinking_endpoint(&self) -> ThinkingEndpoint<'_> {
        ThinkingEndpoint {
            preset: self.preset,
            model: &self.model,
            reasoning_switch: self.reasoning_switch,
        }
    }

    /// Whether the probe found that this profile's model takes native tool calls.
    fn takes_native_tools(&self) -> bool {
        self.tool_calling
            .as_ref()
            .is_some_and(|probe| probe.supported && probe.model == self.model)
    }
}

/// User-editable profile values and an optional write-only API key.
#[derive(Clone)]
pub struct LlmProfileDraft {
    pub name: String,
    pub preset: LlmPreset,
    pub base_url: String,
    pub deployment: Option<String>,
    pub api_version: Option<String>,
    pub model: String,
    pub api_key: Option<String>,
    pub advanced: LlmAdvancedSettings,
    pub capabilities: BTreeSet<LlmApiCapability>,
    pub redact_filenames: bool,
}

/// Explicit credential handling when deleting a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrphanCredentialDisposition {
    Delete,
    Retain,
}

/// Stable normalized failure classes safe for diagnostics and UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LlmTestErrorCategory {
    InvalidConfiguration,
    PolicyDenied,
    ConsentRequired,
    Authentication,
    ModelUnavailable,
    Timeout,
    Tls,
    MalformedResponse,
    Cancelled,
    Transport,
}

impl LlmTestErrorCategory {
    /// The provider failure this category stands for, for callers that keep only the content-free
    /// category (e.g. a `Copy` answer error) but must still report the reason to the user.
    #[must_use]
    pub(crate) const fn into_error(self) -> LlmProfileError {
        match self {
            Self::InvalidConfiguration => LlmProfileError::InvalidConfiguration,
            Self::PolicyDenied => LlmProfileError::PolicyDenied,
            Self::Authentication => LlmProfileError::Authentication,
            Self::ModelUnavailable => LlmProfileError::ModelUnavailable,
            Self::Timeout => LlmProfileError::Timeout,
            Self::Tls => LlmProfileError::Tls,
            Self::MalformedResponse => LlmProfileError::MalformedResponse,
            Self::Cancelled => LlmProfileError::Cancelled,
            Self::ConsentRequired | Self::Transport => LlmProfileError::Transport,
        }
    }
}

/// Content-free profile test outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProfileTestResult {
    pub profile_id: Uuid,
    pub provider: LlmPreset,
    pub locality: EndpointLocality,
    pub success: bool,
    pub category: Option<LlmTestErrorCategory>,
    pub duration_ms: u64,
    pub model_available: Option<bool>,
    pub available_models: Option<Vec<String>>,
    pub capabilities: BTreeSet<LlmApiCapability>,
}

/// Thread-safe profile lifecycle and test capability.
#[derive(Clone)]
pub struct LlmProfileService {
    settings: SettingsStore,
    profiles: Arc<Mutex<LlmProfilesDocument>>,
    /// Tool-calling probes in flight or recently unanswered, with the time the next may start.
    probing: Arc<Mutex<std::collections::HashMap<(Uuid, String), Instant>>>,
    /// The thinking attempt each profile, model and effort accepted in this session (task 0361).
    accepted_thinking: Arc<Mutex<std::collections::HashMap<ThinkingKey, ThinkingAttempt>>>,
    /// Thinking controls learned from the templates of servers on this machine (task 0362).
    learned_thinking: Arc<crate::model_thinking::learned::LearnedThinking>,
    /// Endpoints and models whose template was looked at in this session.
    templates_checked: Arc<Mutex<std::collections::HashSet<(String, String)>>>,
    credentials: Arc<dyn CredentialStore>,
    transport: Arc<dyn LlmProbeTransport>,
    host_policy: LlmHostPolicy,
}

impl LlmProfileService {
    /// Opens a durable profile collection.
    pub fn new(
        settings: SettingsStore,
        credentials: Arc<dyn CredentialStore>,
        transport: Arc<dyn LlmProbeTransport>,
        host_policy: LlmHostPolicy,
    ) -> Result<Self, LlmProfileError> {
        let mut profiles = settings
            .load_document::<LlmProfilesDocument>()
            .map_err(|_| LlmProfileError::Persistence)?
            .unwrap_or_default();
        profiles.prune_dangling_roles();
        let learned_thinking = Arc::new(crate::model_thinking::learned::LearnedThinking::new(
            SettingsStore::new(settings.directory()),
        ));
        Ok(Self {
            settings,
            profiles: Arc::new(Mutex::new(profiles)),
            probing: Arc::default(),
            accepted_thinking: Arc::default(),
            learned_thinking,
            templates_checked: Arc::default(),
            credentials,
            transport,
            host_policy,
        })
    }

    /// Creates an empty collection after the caller has surfaced a load
    /// failure. This keeps the infallible application composition root usable
    /// without pretending the persisted document loaded successfully.
    #[must_use]
    pub fn empty(
        settings: SettingsStore,
        credentials: Arc<dyn CredentialStore>,
        transport: Arc<dyn LlmProbeTransport>,
        host_policy: LlmHostPolicy,
    ) -> Self {
        let learned_thinking = Arc::new(crate::model_thinking::learned::LearnedThinking::new(
            SettingsStore::new(settings.directory()),
        ));
        Self {
            settings,
            profiles: Arc::new(Mutex::new(LlmProfilesDocument::default())),
            probing: Arc::default(),
            accepted_thinking: Arc::default(),
            learned_thinking,
            templates_checked: Arc::default(),
            credentials,
            transport,
            host_policy,
        }
    }

    #[must_use]
    pub fn presets() -> Vec<LlmProfileDraft> {
        [
            discovery::preset_defaults(LlmPreset::Ollama).expect("built-in discovery preset"),
            discovery::preset_defaults(LlmPreset::LmStudio).expect("built-in discovery preset"),
            (LlmPreset::Vllm, "vLLM", "http://127.0.0.1:8000"),
            (LlmPreset::Sglang, "SGLang", "http://127.0.0.1:30000"),
            discovery::preset_defaults(LlmPreset::Omlx).expect("built-in discovery preset"),
            (LlmPreset::MlxServe, "mlx-serve", "http://127.0.0.1:11234"),
            (
                LlmPreset::Unsloth,
                "Unsloth Studio",
                "http://127.0.0.1:8888",
            ),
            (
                LlmPreset::OpenAiCompatible,
                "OpenAI-compatible",
                "https://api.openai.com",
            ),
            (
                LlmPreset::AzureOpenAi,
                "Azure OpenAI",
                "https://example.openai.azure.com",
            ),
            (
                LlmPreset::ModelStudio,
                "Alibaba Cloud Model Studio",
                "https://dashscope.aliyuncs.com/api/v1",
            ),
            (
                LlmPreset::QwenImage,
                "Qwen Image (Alibaba Cloud)",
                "https://dashscope.aliyuncs.com/api/v1",
            ),
        ]
        .into_iter()
        .map(|(preset, name, base_url)| {
            let mut draft = preset_draft(preset, name, base_url);
            if matches!(preset, LlmPreset::ModelStudio | LlmPreset::QwenImage) {
                // Reached over the internet, and it answers the image task API rather than chat.
                draft.capabilities =
                    std::collections::BTreeSet::from([LlmApiCapability::DashscopeTasks]);
                draft.redact_filenames = true;
            }
            if preset == LlmPreset::QwenImage {
                // Named so the image role can be filled without looking the model id up.
                draft.model = "qwen-image".to_owned();
            }
            draft
        })
        .collect()
    }
}

/// Typed generation-profile failure with no response or secret content.
#[derive(Debug, Error, PartialEq)]
pub enum LlmProfileError {
    #[error("invalid LLM profile configuration")]
    InvalidConfiguration,
    #[error("LLM profile not found")]
    NotFound,
    #[error("LLM credential operation failed")]
    Credential,
    #[error("LLM profile persistence failed")]
    Persistence,
    #[error("LLM endpoint denied by administrator policy")]
    PolicyDenied,
    #[error("cloud consent required for host {0}")]
    ConsentRequired(String),
    #[error("no endpoint is assigned to this role")]
    RoleNotAssigned,
    #[error("this role may not use a cloud endpoint until cloud use is allowed")]
    CloudEmbeddingNotAllowed,
    #[error("the image role may not use a cloud endpoint until cloud use is allowed for it")]
    CloudImageNotAllowed,
    #[error("LLM authentication failed")]
    Authentication,
    #[error("LLM model is unavailable")]
    ModelUnavailable,
    #[error("LLM request timed out")]
    Timeout,
    #[error("LLM TLS policy failed")]
    Tls,
    #[error("LLM streaming response was malformed")]
    MalformedResponse,
    /// The model stopped at its token limit (`finish_reason: "length"`), so the reply is cut off.
    /// A model that reasons first may spend the whole limit before it writes.
    #[error("the model's reply was cut off at its token limit")]
    ReplyCutOff,
    #[error("LLM request was cancelled")]
    Cancelled,
    #[error("LLM transport failed")]
    Transport,
}

impl From<LlmError> for LlmProfileError {
    fn from(error: LlmError) -> Self {
        match error {
            LlmError::InvalidConfiguration => Self::InvalidConfiguration,
            LlmError::Authentication => Self::Authentication,
            LlmError::ModelUnavailable => Self::ModelUnavailable,
            LlmError::Timeout => Self::Timeout,
            LlmError::Tls => Self::Tls,
            LlmError::MalformedResponse => Self::MalformedResponse,
            LlmError::ReplyCutOff => Self::ReplyCutOff,
            LlmError::Cancelled => Self::Cancelled,
            LlmError::Transport => Self::Transport,
        }
    }
}

impl LlmProfileError {
    #[must_use]
    pub const fn category(&self) -> LlmTestErrorCategory {
        match self {
            Self::InvalidConfiguration | Self::NotFound | Self::Credential | Self::Persistence => {
                LlmTestErrorCategory::InvalidConfiguration
            }
            Self::PolicyDenied | Self::CloudEmbeddingNotAllowed | Self::CloudImageNotAllowed => {
                LlmTestErrorCategory::PolicyDenied
            }
            Self::ConsentRequired(_) => LlmTestErrorCategory::ConsentRequired,
            Self::RoleNotAssigned => LlmTestErrorCategory::InvalidConfiguration,
            Self::Authentication => LlmTestErrorCategory::Authentication,
            Self::ModelUnavailable => LlmTestErrorCategory::ModelUnavailable,
            Self::Timeout => LlmTestErrorCategory::Timeout,
            Self::Tls => LlmTestErrorCategory::Tls,
            Self::MalformedResponse | Self::ReplyCutOff => LlmTestErrorCategory::MalformedResponse,
            Self::Cancelled => LlmTestErrorCategory::Cancelled,
            Self::Transport => LlmTestErrorCategory::Transport,
        }
    }
}
