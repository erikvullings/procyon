//! Conversions between profile types and transport DTOs.

use super::*;

pub(super) fn assignment_to_dto(
    assignment: RoleAssignment,
    thinking_support: Option<fm_transport_dto::ThinkingSupportDto>,
) -> LlmRoleAssignmentDto {
    LlmRoleAssignmentDto {
        thinking_support,
        profile_id: assignment.profile_id,
        model: assignment.model,
        allow_cloud: assignment.allow_cloud,
        thinking: thinking_to_dto(assignment.thinking),
    }
}

/// What a model supports for thinking, for Settings: `learned` when its template was read on this
/// machine, else the curated list or its family.
pub(super) fn thinking_support_dto(
    entry: &crate::agent::model_thinking::ModelThinking,
    learned: Option<&crate::agent::model_thinking::learned::LearnedEntry>,
) -> fm_transport_dto::ThinkingSupportDto {
    use crate::agent::model_thinking::{LevelName, ThinkingKind};
    use fm_transport_dto::ThinkingOriginDto;
    let levels = [
        (LevelName::Low, ThinkingEffortDto::Low),
        (LevelName::Medium, ThinkingEffortDto::Medium),
        (LevelName::High, ThinkingEffortDto::High),
    ]
    .into_iter()
    .filter(|(level, _)| entry.level(*level).is_some())
    .map(|(_, dto)| dto)
    .collect();
    let origin = match (learned, entry.family) {
        (Some(_), _) => ThinkingOriginDto::Template,
        (None, true) => ThinkingOriginDto::Family,
        (None, false) => ThinkingOriginDto::Card,
    };
    fm_transport_dto::ThinkingSupportDto {
        thinks: entry.thinking != ThinkingKind::None,
        can_turn_off: entry.thinking == ThinkingKind::Toggle,
        default_on: entry.default_on,
        levels,
        verified: !entry.family,
        source: entry.source.clone(),
        note: entry.note.clone(),
        origin,
        learned_at: learned.map(|learned| learned.learned_at.clone()),
        list_entry: learned.and_then(list_entry),
    }
}

/// A learned entry as it would go into `model_thinking.json`.
pub(super) fn list_entry(
    learned: &crate::agent::model_thinking::learned::LearnedEntry,
) -> Option<String> {
    let mut entry = learned.thinking.clone();
    entry.matches = vec![learned.model.to_ascii_lowercase()];
    entry.source = learned.model.clone();
    entry.tested = vec![format!(
        "Read from the chat template {} serves ({}).",
        learned.endpoint,
        learned.learned_at.get(..10).unwrap_or(&learned.learned_at)
    )];
    serde_json::to_string_pretty(&entry).ok()
}

pub(crate) fn thinking_to_dto(effort: ThinkingEffort) -> ThinkingEffortDto {
    match effort {
        ThinkingEffort::Auto => ThinkingEffortDto::Auto,
        ThinkingEffort::Off => ThinkingEffortDto::Off,
        ThinkingEffort::Low => ThinkingEffortDto::Low,
        ThinkingEffort::Medium => ThinkingEffortDto::Medium,
        ThinkingEffort::High => ThinkingEffortDto::High,
    }
}

pub(crate) fn thinking_from_dto(effort: ThinkingEffortDto) -> ThinkingEffort {
    match effort {
        ThinkingEffortDto::Auto => ThinkingEffort::Auto,
        ThinkingEffortDto::Off => ThinkingEffort::Off,
        ThinkingEffortDto::Low => ThinkingEffort::Low,
        ThinkingEffortDto::Medium => ThinkingEffort::Medium,
        ThinkingEffortDto::High => ThinkingEffort::High,
    }
}

pub(crate) fn role_from_dto(role: LlmRoleDto) -> LlmRole {
    match role {
        LlmRoleDto::Chat => LlmRole::Chat,
        LlmRoleDto::Embeddings => LlmRole::Embeddings,
        LlmRoleDto::Image => LlmRole::Image,
        LlmRoleDto::Vision => LlmRole::Vision,
    }
}

pub(crate) fn role_input_from_dto(request: SaveLlmRoleRequestDto) -> RoleAssignmentInput {
    RoleAssignmentInput {
        profile_id: request.profile_id,
        model: request.model,
        allow_cloud: request.allow_cloud,
        thinking: request.thinking.map(thinking_from_dto),
    }
}

pub(crate) fn model_limits_to_dto(limits: LlmModelLimits) -> LlmModelLimitsDto {
    LlmModelLimitsDto {
        context_window: limits.context_window,
        maximum_answer_tokens: limits.maximum_answer_tokens,
        context_window_cap: MAX_GENERATION_CONTEXT_WINDOW,
        maximum_answer_tokens_cap: MAX_GENERATION_CONTEXT_WINDOW,
    }
}

pub(crate) fn draft_from_dto(request: SaveLlmProfileRequestDto) -> LlmProfileDraft {
    LlmProfileDraft {
        name: request.name,
        preset: preset_from_dto(request.preset),
        base_url: request.base_url,
        deployment: request.deployment,
        api_version: request.api_version,
        model: request.model,
        api_key: request.credential.map(|credential| credential.api_key),
        advanced: advanced_from_dto(request.advanced),
        capabilities: request
            .capabilities
            .into_iter()
            .map(capability_from_dto)
            .collect(),
        redact_filenames: request.redact_filenames,
        protocol: request.protocol.map(protocol_from_dto),
        tool_dialect: request.tool_dialect,
    }
}

pub(crate) fn profile_to_dto(profile: LlmProfile) -> Result<LlmProfileDto, LlmProfileError> {
    let locality = normalize_endpoint_locality(&profile.base_url)?;
    Ok(LlmProfileDto {
        id: profile.id,
        name: profile.name,
        preset: preset_to_dto(profile.preset),
        base_url: profile.base_url,
        deployment: profile.deployment,
        api_version: profile.api_version,
        model: profile.model,
        has_credential: profile.credential_ref.is_some(),
        advanced: advanced_to_dto(profile.advanced),
        capabilities: profile
            .capabilities
            .into_iter()
            .map(capability_to_dto)
            .collect(),
        locality: locality_to_dto(locality),
        consented_host: profile.consented_host,
        redact_filenames: profile.redact_filenames,
        protocol: protocol_to_dto(profile.protocol),
        tool_dialect: profile.tool_dialect,
        tool_calling: profile
            .tool_calling
            .map(|probe| fm_transport_dto::ToolCallingProbeDto {
                model: probe.model,
                supported: probe.supported,
            }),
    })
}

pub(crate) fn preset_to_profile_dto(draft: LlmProfileDraft) -> LlmProfilePresetDto {
    LlmProfilePresetDto {
        name: draft.name,
        preset: preset_to_dto(draft.preset),
        base_url: draft.base_url,
        deployment: draft.deployment,
        api_version: draft.api_version,
        model: draft.model,
        advanced: advanced_to_dto(draft.advanced),
        capabilities: draft
            .capabilities
            .into_iter()
            .map(capability_to_dto)
            .collect(),
        redact_filenames: draft.redact_filenames,
        protocol: protocol_to_dto(draft.protocol.unwrap_or_default()),
    }
}

pub(crate) fn profile_to_export_dto(profile: LlmProfile) -> LlmProfileExportDto {
    LlmProfileExportDto {
        name: profile.name,
        preset: preset_to_dto(profile.preset),
        base_url: profile.base_url,
        deployment: profile.deployment,
        api_version: profile.api_version,
        model: profile.model,
        advanced: advanced_to_dto(profile.advanced),
        capabilities: profile
            .capabilities
            .into_iter()
            .map(capability_to_dto)
            .collect(),
        redact_filenames: profile.redact_filenames,
        protocol: protocol_to_dto(profile.protocol),
    }
}

pub(crate) fn test_result_to_dto(result: LlmProfileTestResult) -> LlmProfileTestResultDto {
    LlmProfileTestResultDto {
        profile_id: result.profile_id,
        provider: preset_to_dto(result.provider),
        locality: locality_to_dto(result.locality),
        success: result.success,
        category: result.category.map(test_category_to_dto),
        duration_ms: result.duration_ms,
        model_available: result.model_available,
        available_models: result.available_models,
        capabilities: result
            .capabilities
            .into_iter()
            .map(capability_to_dto)
            .collect(),
    }
}

pub(crate) fn disposition_from_dto(
    disposition: OrphanLlmCredentialDispositionDto,
) -> OrphanCredentialDisposition {
    match disposition {
        OrphanLlmCredentialDispositionDto::Delete => OrphanCredentialDisposition::Delete,
        OrphanLlmCredentialDispositionDto::Retain => OrphanCredentialDisposition::Retain,
    }
}

pub(super) fn preset_from_dto(value: LlmPresetDto) -> LlmPreset {
    match value {
        LlmPresetDto::Ollama => LlmPreset::Ollama,
        LlmPresetDto::LmStudio => LlmPreset::LmStudio,
        LlmPresetDto::Vllm => LlmPreset::Vllm,
        LlmPresetDto::Sglang => LlmPreset::Sglang,
        LlmPresetDto::Omlx => LlmPreset::Omlx,
        LlmPresetDto::MlxServe => LlmPreset::MlxServe,
        LlmPresetDto::Unsloth => LlmPreset::Unsloth,
        LlmPresetDto::OpenAiCompatible => LlmPreset::OpenAiCompatible,
        LlmPresetDto::AzureOpenAi => LlmPreset::AzureOpenAi,
        LlmPresetDto::ModelStudio => LlmPreset::ModelStudio,
        LlmPresetDto::QwenImage => LlmPreset::QwenImage,
    }
}

pub(super) fn preset_to_dto(value: LlmPreset) -> LlmPresetDto {
    match value {
        LlmPreset::Ollama => LlmPresetDto::Ollama,
        LlmPreset::LmStudio => LlmPresetDto::LmStudio,
        LlmPreset::Vllm => LlmPresetDto::Vllm,
        LlmPreset::Sglang => LlmPresetDto::Sglang,
        LlmPreset::Omlx => LlmPresetDto::Omlx,
        LlmPreset::MlxServe => LlmPresetDto::MlxServe,
        LlmPreset::Unsloth => LlmPresetDto::Unsloth,
        LlmPreset::OpenAiCompatible => LlmPresetDto::OpenAiCompatible,
        LlmPreset::AzureOpenAi => LlmPresetDto::AzureOpenAi,
        LlmPreset::ModelStudio => LlmPresetDto::ModelStudio,
        LlmPreset::QwenImage => LlmPresetDto::QwenImage,
    }
}

pub(super) fn capability_from_dto(value: LlmApiCapabilityDto) -> LlmApiCapability {
    match value {
        LlmApiCapabilityDto::ChatCompletions => LlmApiCapability::ChatCompletions,
        LlmApiCapabilityDto::Responses => LlmApiCapability::Responses,
        LlmApiCapabilityDto::ModelDiscovery => LlmApiCapability::ModelDiscovery,
        LlmApiCapabilityDto::ImageGenerations => LlmApiCapability::ImageGenerations,
        LlmApiCapabilityDto::DashscopeTasks => LlmApiCapability::DashscopeTasks,
        LlmApiCapabilityDto::Vision => LlmApiCapability::Vision,
    }
}

pub(super) fn capability_to_dto(value: LlmApiCapability) -> LlmApiCapabilityDto {
    match value {
        LlmApiCapability::ChatCompletions => LlmApiCapabilityDto::ChatCompletions,
        LlmApiCapability::Responses => LlmApiCapabilityDto::Responses,
        LlmApiCapability::ModelDiscovery => LlmApiCapabilityDto::ModelDiscovery,
        LlmApiCapability::ImageGenerations => LlmApiCapabilityDto::ImageGenerations,
        LlmApiCapability::DashscopeTasks => LlmApiCapabilityDto::DashscopeTasks,
        LlmApiCapability::Vision => LlmApiCapabilityDto::Vision,
    }
}

pub(super) fn advanced_from_dto(value: LlmAdvancedSettingsDto) -> LlmAdvancedSettings {
    LlmAdvancedSettings {
        context_window: value.context_window,
        maximum_answer_tokens: value.maximum_answer_tokens,
        temperature: value.temperature,
        timeout_seconds: value.timeout_seconds,
        tls_policy: match value.tls_policy {
            LlmTlsPolicyDto::RequireValidCertificate => LlmTlsPolicy::RequireValidCertificate,
            LlmTlsPolicyDto::RequireHttps => LlmTlsPolicy::RequireHttps,
        },
        custom_headers: value.custom_headers,
    }
}

pub(super) fn advanced_to_dto(value: LlmAdvancedSettings) -> LlmAdvancedSettingsDto {
    LlmAdvancedSettingsDto {
        context_window: value.context_window,
        maximum_answer_tokens: value.maximum_answer_tokens,
        temperature: value.temperature,
        timeout_seconds: value.timeout_seconds,
        tls_policy: match value.tls_policy {
            LlmTlsPolicy::RequireValidCertificate => LlmTlsPolicyDto::RequireValidCertificate,
            LlmTlsPolicy::RequireHttps => LlmTlsPolicyDto::RequireHttps,
        },
        custom_headers: value.custom_headers,
    }
}

pub(crate) fn locality_to_dto(value: EndpointLocality) -> LlmEndpointLocalityDto {
    match value {
        EndpointLocality::Loopback => LlmEndpointLocalityDto::Loopback,
        EndpointLocality::Cloud => LlmEndpointLocalityDto::Cloud,
    }
}

pub(super) fn test_category_to_dto(value: LlmTestErrorCategory) -> LlmTestErrorCategoryDto {
    match value {
        LlmTestErrorCategory::InvalidConfiguration => LlmTestErrorCategoryDto::InvalidConfiguration,
        LlmTestErrorCategory::PolicyDenied => LlmTestErrorCategoryDto::PolicyDenied,
        LlmTestErrorCategory::ConsentRequired => LlmTestErrorCategoryDto::ConsentRequired,
        LlmTestErrorCategory::Authentication => LlmTestErrorCategoryDto::Authentication,
        LlmTestErrorCategory::ModelUnavailable => LlmTestErrorCategoryDto::ModelUnavailable,
        LlmTestErrorCategory::Timeout => LlmTestErrorCategoryDto::Timeout,
        LlmTestErrorCategory::Tls => LlmTestErrorCategoryDto::Tls,
        LlmTestErrorCategory::MalformedResponse => LlmTestErrorCategoryDto::MalformedResponse,
        LlmTestErrorCategory::Cancelled => LlmTestErrorCategoryDto::Cancelled,
        LlmTestErrorCategory::Transport => LlmTestErrorCategoryDto::Transport,
    }
}

pub(crate) fn protocol_to_dto(
    protocol: sendril_llm::WireProtocol,
) -> fm_transport_dto::LlmWireProtocolDto {
    use fm_transport_dto::LlmWireProtocolDto as D;
    use sendril_llm::WireProtocol as P;
    match protocol {
        P::OpenAiChat => D::OpenAiChat,
        P::Ollama => D::Ollama,
        P::AnthropicMessages => D::AnthropicMessages,
        P::OpenAiResponses => D::OpenAiResponses,
        P::Gemini => D::Gemini,
    }
}

pub(crate) fn protocol_from_dto(
    protocol: fm_transport_dto::LlmWireProtocolDto,
) -> sendril_llm::WireProtocol {
    use fm_transport_dto::LlmWireProtocolDto as D;
    use sendril_llm::WireProtocol as P;
    match protocol {
        D::OpenAiChat => P::OpenAiChat,
        D::Ollama => P::Ollama,
        D::AnthropicMessages => P::AnthropicMessages,
        D::OpenAiResponses => P::OpenAiResponses,
        D::Gemini => P::Gemini,
    }
}
