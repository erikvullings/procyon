//! Transport types for named OpenAI-compatible generation profiles.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

/// The wire protocol of a profile's endpoint (task 0466).
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LlmWireProtocolDto {
    #[default]
    OpenAiChat,
    Ollama,
    AnthropicMessages,
    OpenAiResponses,
    Gemini,
}

#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LlmPresetDto {
    Ollama,
    LmStudio,
    Vllm,
    Sglang,
    Omlx,
    MlxServe,
    /// Unsloth Studio, a local app serving an OpenAI-compatible API on the Studio port.
    Unsloth,
    OpenAiCompatible,
    AzureOpenAi,
    /// Alibaba Cloud Model Studio, whose `qwen-image` and `wan*` models answer the async task API.
    ModelStudio,
    /// Model Studio's Qwen-Image model, with its model id already filled in.
    QwenImage,
}

#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LlmApiCapabilityDto {
    ChatCompletions,
    Responses,
    ModelDiscovery,
    /// Answers `POST {base}/v1/images/generations`.
    ImageGenerations,
    /// Answers Model Studio's async text-to-image task API.
    DashscopeTasks,
    /// Reads images sent in chat messages.
    Vision,
}

#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LlmEndpointLocalityDto {
    Loopback,
    Cloud,
}

#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LlmTlsPolicyDto {
    RequireValidCertificate,
    RequireHttps,
}

/// Conservative generation and transport settings.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmAdvancedSettingsDto {
    pub context_window: u32,
    /// A cap on each answer's tokens; `null` sends none, so answers are never cut off.
    #[serde(default)]
    pub maximum_answer_tokens: Option<u32>,
    pub temperature: f32,
    pub timeout_seconds: u64,
    pub tls_policy: LlmTlsPolicyDto,
    pub custom_headers: BTreeMap<String, String>,
}

/// A saved generation profile. Secret material and its opaque store ID are
/// structurally absent.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmProfileDto {
    pub id: Uuid,
    pub name: String,
    pub preset: LlmPresetDto,
    pub base_url: String,
    pub deployment: Option<String>,
    pub api_version: Option<String>,
    pub model: String,
    pub has_credential: bool,
    pub advanced: LlmAdvancedSettingsDto,
    pub capabilities: BTreeSet<LlmApiCapabilityDto>,
    pub locality: LlmEndpointLocalityDto,
    pub consented_host: Option<String>,
    pub redact_filenames: bool,
    /// The endpoint's wire protocol; profiles saved before it existed read as OpenAI chat.
    #[serde(default)]
    pub protocol: LlmWireProtocolDto,
    /// What the background probe found about native tool calls; absent until it has answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calling: Option<ToolCallingProbeDto>,
    /// The names the agent's tools are presented in; absent is our own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_dialect: Option<String>,
}

/// Whether a model answered the tool-calling probe with a tool call (task 0339).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallingProbeDto {
    /// The model that was asked.
    pub model: String,
    /// Whether it called the probe tool.
    pub supported: bool,
}

/// Safe preset defaults returned to profile editors.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmProfilePresetDto {
    pub name: String,
    pub preset: LlmPresetDto,
    pub base_url: String,
    pub deployment: Option<String>,
    pub api_version: Option<String>,
    pub model: String,
    pub advanced: LlmAdvancedSettingsDto,
    pub capabilities: BTreeSet<LlmApiCapabilityDto>,
    pub redact_filenames: bool,
    /// The endpoint's wire protocol; profiles saved before it existed read as OpenAI chat.
    #[serde(default)]
    pub protocol: LlmWireProtocolDto,
}

/// Write-only secret input. Its debug representation never includes the key.
#[derive(Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmCredentialInputDto {
    /// API key or token to place in protected credential storage.
    pub api_key: String,
}

impl fmt::Debug for LlmCredentialInputDto {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LlmCredentialInputDto")
            .field("api_key", &"<redacted>")
            .finish()
    }
}

/// Create/update payload. An omitted credential preserves the saved
/// credential during update and creates a credential-free profile on create.
#[allow(missing_docs)]
#[derive(Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveLlmProfileRequestDto {
    pub name: String,
    pub preset: LlmPresetDto,
    pub base_url: String,
    pub deployment: Option<String>,
    pub api_version: Option<String>,
    pub model: String,
    pub credential: Option<LlmCredentialInputDto>,
    pub advanced: LlmAdvancedSettingsDto,
    pub capabilities: BTreeSet<LlmApiCapabilityDto>,
    pub redact_filenames: bool,
    /// The endpoint's wire protocol the person chose; absent, the address decides
    /// (`api.anthropic.com` is Anthropic Messages), then OpenAI chat. A choice is never replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<LlmWireProtocolDto>,
    /// The names the agent's tools are presented in (`canonical`, `qwen-code`); absent is our
    /// own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_dialect: Option<String>,
}

/// Explicit treatment of a profile's credential during deletion.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum OrphanLlmCredentialDispositionDto {
    Delete,
    Retain,
}

/// Profile deletion request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteLlmProfileRequestDto {
    /// Whether to delete or retain the credential after removing the profile.
    pub credential_disposition: OrphanLlmCredentialDispositionDto,
}

/// A feature that uses a model; see the settings model (task 0322).
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LlmRoleDto {
    Chat,
    Embeddings,
    Image,
    Vision,
}

/// How much a model should think before answering (task 0361). `auto` keeps thinking off on
/// local servers and leaves cloud models at their provider's default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ThinkingEffortDto {
    /// Off on local servers, the provider's default in the cloud.
    #[default]
    Auto,
    /// No thinking, where the model allows it.
    Off,
    /// A little thinking.
    Low,
    /// Moderate thinking.
    Medium,
    /// Thorough thinking.
    High,
}

/// Where what is known about a model's thinking comes from (task 0362).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ThinkingOriginDto {
    /// Read from the chat template the server uses for this model.
    Template,
    /// The curated list, read from the model's card and template on Hugging Face.
    Card,
    /// A guess from the model's family.
    Family,
}

/// What a model supports for thinking, from its chat template and model card (task 0361).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThinkingSupportDto {
    /// Whether the model thinks at all.
    pub thinks: bool,
    /// Whether thinking can be turned off.
    pub can_turn_off: bool,
    /// Whether it thinks when nothing is asked.
    pub default_on: bool,
    /// The efforts that change how much it thinks; empty when it only switches on and off.
    pub levels: Vec<ThinkingEffortDto>,
    /// Whether the entry was read from this model's own card; `false` for a family fallback, whose
    /// levels are tried rather than known.
    pub verified: bool,
    /// The Hugging Face repository the entry was read from.
    pub source: String,
    /// What else the card says about thinking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Where this comes from.
    pub origin: ThinkingOriginDto,
    /// When it was read from the template, RFC 3339 (`template` origin only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learned_at: Option<String>,
    /// The entry as it would go into the curated list, JSON (`template` origin only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_entry: Option<String>,
}

/// One role's endpoint, model and cloud permission.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmRoleAssignmentDto {
    pub profile_id: Uuid,
    pub model: String,
    pub allow_cloud: bool,
    /// The default thinking effort of the role's replies (chat role).
    #[serde(default)]
    pub thinking: ThinkingEffortDto,
    /// What the role's model supports for thinking, when its family is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_support: Option<ThinkingSupportDto>,
}

/// The configured role bindings. An absent role is not assigned.
#[allow(missing_docs)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmRolesDto {
    pub chat: Option<LlmRoleAssignmentDto>,
    pub embeddings: Option<LlmRoleAssignmentDto>,
    pub image: Option<LlmRoleAssignmentDto>,
    pub vision: Option<LlmRoleAssignmentDto>,
}

/// Request to bind a role to an endpoint and model.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveLlmRoleRequestDto {
    pub profile_id: Uuid,
    pub model: String,
    pub allow_cloud: bool,
    /// The default thinking effort; absent keeps the current one.
    #[serde(default)]
    pub thinking: Option<ThinkingEffortDto>,
}

/// Request to classify an endpoint URL as local or cloud before it is saved.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClassifyLlmEndpointRequestDto {
    pub base_url: String,
}

/// Activation request carrying explicit informed cloud consent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ActivateLlmProfileRequestDto {
    /// Whether the user consented to sending prompts and retrieved excerpts to
    /// the profile's normalized cloud host.
    pub consent: bool,
}

#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LlmTestErrorCategoryDto {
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

/// Content-free result of a bounded synthetic profile test.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmProfileTestResultDto {
    pub profile_id: Uuid,
    pub provider: LlmPresetDto,
    pub locality: LlmEndpointLocalityDto,
    pub success: bool,
    pub category: Option<LlmTestErrorCategoryDto>,
    pub duration_ms: u64,
    pub model_available: Option<bool>,
    pub available_models: Option<Vec<String>>,
    pub capabilities: BTreeSet<LlmApiCapabilityDto>,
}

/// Effective model-advertised generation limits, or null when undiscoverable.
#[allow(missing_docs)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmModelLimitsDto {
    pub context_window: Option<u32>,
    pub maximum_answer_tokens: Option<u32>,
    pub context_window_cap: u32,
    pub maximum_answer_tokens_cap: u32,
}

/// Exportable non-secret profile configuration.
#[allow(missing_docs)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmProfileExportDto {
    pub name: String,
    pub preset: LlmPresetDto,
    pub base_url: String,
    pub deployment: Option<String>,
    pub api_version: Option<String>,
    pub model: String,
    pub advanced: LlmAdvancedSettingsDto,
    pub capabilities: BTreeSet<LlmApiCapabilityDto>,
    pub redact_filenames: bool,
    /// The endpoint's wire protocol; profiles saved before it existed read as OpenAI chat.
    #[serde(default)]
    pub protocol: LlmWireProtocolDto,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_only_credential_debug_does_not_expose_secret() {
        let input = LlmCredentialInputDto {
            api_key: "secret-value".to_owned(),
        };
        assert!(!format!("{input:?}").contains("secret-value"));
    }

    #[test]
    fn profile_response_has_presence_only_and_no_credential_id() {
        let value = serde_json::to_value(LlmProfileDto {
            id: Uuid::nil(),
            name: "Local".to_owned(),
            preset: LlmPresetDto::Ollama,
            base_url: "http://127.0.0.1:11434".to_owned(),
            deployment: None,
            api_version: None,
            model: "model".to_owned(),
            has_credential: true,
            advanced: LlmAdvancedSettingsDto {
                context_window: 8_192,
                maximum_answer_tokens: None,
                temperature: 0.2,
                timeout_seconds: 30,
                tls_policy: LlmTlsPolicyDto::RequireValidCertificate,
                custom_headers: BTreeMap::new(),
            },
            capabilities: BTreeSet::from([LlmApiCapabilityDto::ChatCompletions]),
            locality: LlmEndpointLocalityDto::Loopback,
            consented_host: None,
            redact_filenames: false,
            protocol: LlmWireProtocolDto::default(),
            tool_calling: None,
            tool_dialect: None,
        })
        .unwrap();
        let encoded = value.to_string();
        assert!(encoded.contains("\"hasCredential\":true"));
        assert!(!encoded.to_ascii_lowercase().contains("credentialref"));
        assert!(!encoded.to_ascii_lowercase().contains("apikey"));
    }

    #[test]
    fn unknown_model_limits_are_explicit_null_with_backend_caps() {
        let value = serde_json::to_value(LlmModelLimitsDto {
            context_window: None,
            maximum_answer_tokens: None,
            context_window_cap: 1_048_576,
            maximum_answer_tokens_cap: 1_048_576,
        })
        .unwrap();
        assert_eq!(value["contextWindow"], serde_json::Value::Null);
        assert_eq!(value["maximumAnswerTokens"], serde_json::Value::Null);
        assert_eq!(value["contextWindowCap"], 1_048_576);
        assert_eq!(value["maximumAnswerTokensCap"], 1_048_576);
    }
}

/// A loopback endpoint that returned a model list.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DetectedLlmServerDto {
    /// Kind accepted when configuring the endpoint.
    pub preset: LlmPresetDto,
    /// Preset display name.
    pub name: String,
    /// Loopback URL on the host running Procyon.
    pub base_url: String,
    /// Available model IDs.
    pub models: Vec<String>,
}

/// First-run setup and reminder state for the current installation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LlmDiscoveryStatusDto {
    /// Whether this host permits local model discovery.
    pub loopback_available: bool,
    /// Offer setup automatically when there is no saved endpoint.
    pub first_run_pending: bool,
    /// Remind the user in AI settings after choosing Later.
    pub show_banner: bool,
}

/// User decisions made in local endpoint setup.
#[allow(missing_docs)]
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LlmDiscoveryChoiceDto {
    Later,
    Complete,
    Reset,
    Use { preset: LlmPresetDto, model: String },
}
