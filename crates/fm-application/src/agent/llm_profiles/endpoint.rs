//! Endpoint handling: the administrator host policy, normalising a configured base URL, and the
//! provider-specific chat, images and Ollama URLs built from it.

use super::*;

/// Administrator-owned outbound host policy.
#[derive(Debug, Clone)]
pub struct LlmHostPolicy {
    pub(super) allowed_cloud_hosts: BTreeSet<String>,
    pub(super) allow_loopback: bool,
    pub(super) allow_all_cloud_hosts: bool,
}

impl LlmHostPolicy {
    #[must_use]
    pub fn desktop() -> Self {
        Self {
            allowed_cloud_hosts: BTreeSet::new(),
            allow_loopback: true,
            allow_all_cloud_hosts: true,
        }
    }

    /// The server posture: the administrator's host list and nothing else - not even the machine's
    /// own loopback, which would let any browser user point this server at services on itself.
    #[must_use]
    pub fn server(allowed_cloud_hosts: impl IntoIterator<Item = String>) -> Self {
        Self::server_with_loopback(allowed_cloud_hosts, false)
    }

    /// The server posture with the loopback branch opened on purpose
    /// (`PROCYON_LLM_ALLOW_LOOPBACK`, task 0325). A single-user server that runs a model on the same
    /// machine needs this; a shared one should not have it, because every browser user of that
    /// server can then make it contact its own localhost.
    #[must_use]
    pub fn server_with_loopback(
        allowed_cloud_hosts: impl IntoIterator<Item = String>,
        allow_loopback: bool,
    ) -> Self {
        Self {
            allowed_cloud_hosts: allowed_cloud_hosts
                .into_iter()
                .map(|host| host.to_ascii_lowercase())
                .collect(),
            allow_loopback,
            allow_all_cloud_hosts: false,
        }
    }

    pub(super) fn permits(&self, endpoint: &NormalizedEndpoint) -> bool {
        // Private LAN endpoints are local for consent but stay under the administrator's host list.
        if endpoint.loopback {
            return self.allow_loopback;
        }
        self.allow_all_cloud_hosts || self.allowed_cloud_hosts.contains(&endpoint.host)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NormalizedEndpoint {
    pub(super) base_url: String,
    pub(super) host: String,
    pub(super) locality: EndpointLocality,
    /// True only for the loopback interface; private LAN endpoints are local but not loopback.
    pub(super) loopback: bool,
}

pub(super) fn normalize_endpoint(value: &str) -> Result<NormalizedEndpoint, LlmProfileError> {
    let mut url = Url::parse(value).map_err(|_| LlmProfileError::InvalidConfiguration)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(LlmProfileError::InvalidConfiguration);
    }

    let host = url.host().ok_or(LlmProfileError::InvalidConfiguration)?;
    let loopback = match host {
        Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(address) => address.is_loopback(),
        Host::Ipv6(address) => address.is_loopback(),
    };
    let private_lan = match host {
        Host::Ipv4(address) => address.is_private() || address.is_link_local(),
        Host::Ipv6(address) => {
            let first = address.segments()[0];
            // Unique-local fc00::/7 and link-local fe80::/10.
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
        Host::Domain(_) => false,
    };
    let locality = if loopback || private_lan {
        EndpointLocality::Loopback
    } else {
        EndpointLocality::Cloud
    };
    let host = url
        .host_str()
        .ok_or(LlmProfileError::InvalidConfiguration)?
        .to_ascii_lowercase();
    let normalized_path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&normalized_path);
    Ok(NormalizedEndpoint {
        base_url: url.to_string().trim_end_matches('/').to_owned(),
        host,
        locality,
        loopback,
    })
}

pub(crate) fn normalize_endpoint_locality(
    value: &str,
) -> Result<EndpointLocality, LlmProfileError> {
    normalize_endpoint(value).map(|endpoint| endpoint.locality)
}

/// Classifies an endpoint URL for the editor, so the UI never re-implements the rule.
pub fn classify_endpoint(value: &str) -> Result<EndpointLocality, LlmProfileError> {
    normalize_endpoint_locality(value)
}

pub(super) fn chat_completions_url(
    profile: &LlmProfile,
    endpoint: &NormalizedEndpoint,
) -> Result<String, LlmProfileError> {
    if profile.preset == LlmPreset::AzureOpenAi {
        let deployment = profile
            .deployment
            .as_deref()
            .filter(|value| !value.is_empty())
            .ok_or(LlmProfileError::InvalidConfiguration)?;
        let api_version = profile
            .api_version
            .as_deref()
            .filter(|value| !value.is_empty())
            .ok_or(LlmProfileError::InvalidConfiguration)?;
        return Ok(format!(
            "{}/openai/deployments/{}/chat/completions?api-version={}",
            endpoint.base_url,
            percent_encoding::utf8_percent_encode(deployment, percent_encoding::NON_ALPHANUMERIC),
            percent_encoding::utf8_percent_encode(api_version, percent_encoding::NON_ALPHANUMERIC)
        ));
    }
    match profile.protocol {
        sendril_llm::WireProtocol::AnthropicMessages => {
            return Ok(anthropic_messages_url(endpoint));
        }
        sendril_llm::WireProtocol::OpenAiResponses => return Ok(responses_url(endpoint)),
        sendril_llm::WireProtocol::Gemini => {
            return Ok(gemini_stream_url(endpoint, &profile.model));
        }
        sendril_llm::WireProtocol::OpenAiChat | sendril_llm::WireProtocol::Ollama => {}
    }
    Ok(openai_chat_url(endpoint))
}

/// The chat-completions URL of an OpenAI-compatible endpoint, whether its base URL ends in `/v1`.
pub(super) fn openai_chat_url(endpoint: &NormalizedEndpoint) -> String {
    let base = endpoint
        .base_url
        .strip_suffix("/v1")
        .unwrap_or(&endpoint.base_url);
    format!("{base}/v1/chat/completions")
}

/// The Messages URL of an Anthropic endpoint (task 0466).
pub(super) fn anthropic_messages_url(endpoint: &NormalizedEndpoint) -> String {
    let base = endpoint.base_url.trim_end_matches('/');
    if base.ends_with("/messages") {
        base.to_owned()
    } else {
        format!("{}/v1/messages", base.strip_suffix("/v1").unwrap_or(base))
    }
}

/// The Responses URL of an OpenAI endpoint (task 0466).
pub(super) fn responses_url(endpoint: &NormalizedEndpoint) -> String {
    let base = endpoint.base_url.trim_end_matches('/');
    format!("{}/v1/responses", base.strip_suffix("/v1").unwrap_or(base))
}

/// What a model id keeps unescaped in a URL path: its usual `-`, `.` and `_`.
const MODEL_SEGMENT: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_');

/// The streaming Gemini URL of a model (task 0466).
pub(super) fn gemini_stream_url(endpoint: &NormalizedEndpoint, model: &str) -> String {
    let base = endpoint.base_url.trim_end_matches('/');
    let base = base.strip_suffix("/v1beta").unwrap_or(base);
    let model = model.strip_prefix("models/").unwrap_or(model);
    format!(
        "{base}/v1beta/models/{}:streamGenerateContent?alt=sse",
        percent_encoding::utf8_percent_encode(model, MODEL_SEGMENT)
    )
}

/// The header a profile's key travels in, and whether it carries the bare key (`x-api-key`,
/// `x-goog-api-key`, Azure's `api-key`) or `Bearer <key>` (`authorization`). One answer for both
/// questions, so the header and the value cannot disagree.
fn key_style(profile: &LlmProfile) -> (&'static str, bool) {
    if let Some(header) = profile.protocol.key_header() {
        (header, true)
    } else if profile.preset == LlmPreset::AzureOpenAi {
        ("api-key", true)
    } else {
        ("authorization", false)
    }
}

/// The header a profile's key travels in.
pub(super) fn api_key_header(profile: &LlmProfile) -> &'static str {
    key_style(profile).0
}

/// The value of that header for `key`.
pub(super) fn api_key_value(profile: &LlmProfile, key: String) -> String {
    if key_style(profile).1 {
        key
    } else {
        format!("Bearer {key}")
    }
}

/// The images endpoint of the same OpenAI-style provider (task 0325). Azure addresses a deployment
/// directly; everything else, local servers included, answers under `/v1/images/generations`.
pub(super) fn images_url(
    profile: &LlmProfile,
    endpoint: &NormalizedEndpoint,
) -> Result<String, LlmProfileError> {
    if profile.preset == LlmPreset::AzureOpenAi {
        let deployment = profile
            .deployment
            .as_deref()
            .filter(|value| !value.is_empty())
            .ok_or(LlmProfileError::InvalidConfiguration)?;
        let api_version = profile
            .api_version
            .as_deref()
            .filter(|value| !value.is_empty())
            .ok_or(LlmProfileError::InvalidConfiguration)?;
        return Ok(format!(
            "{}/openai/deployments/{}/images/generations?api-version={}",
            endpoint.base_url,
            percent_encoding::utf8_percent_encode(deployment, percent_encoding::NON_ALPHANUMERIC),
            percent_encoding::utf8_percent_encode(api_version, percent_encoding::NON_ALPHANUMERIC)
        ));
    }
    let base = endpoint
        .base_url
        .strip_suffix("/v1")
        .unwrap_or(&endpoint.base_url);
    Ok(format!("{base}/v1/images/generations"))
}

/// The `{origin}/api/v1` prefix a Model Studio endpoint is reached under, whether the person typed
/// the origin or the versioned prefix itself.
pub(super) fn model_studio_prefix(endpoint: &NormalizedEndpoint) -> String {
    let trimmed = endpoint.base_url.trim_end_matches('/');
    let origin = trimmed.strip_suffix("/api/v1").unwrap_or(trimmed);
    format!("{origin}/api/v1")
}

pub(super) fn ollama_chat_url(endpoint: &NormalizedEndpoint) -> String {
    let base = endpoint
        .base_url
        .strip_suffix("/v1")
        .unwrap_or(&endpoint.base_url);
    format!("{base}/api/chat")
}

impl LlmProfileService {
    pub(super) fn enforce_policy(
        &self,
        endpoint: &NormalizedEndpoint,
        tls: LlmTlsPolicy,
    ) -> Result<(), LlmProfileError> {
        if tls == LlmTlsPolicy::RequireHttps && !endpoint.base_url.starts_with("https://") {
            return Err(LlmProfileError::Tls);
        }
        self.host_policy
            .permits(endpoint)
            .then_some(())
            .ok_or(LlmProfileError::PolicyDenied)
    }
}
