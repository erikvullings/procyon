//! The model endpoint as `sendril-llm` wants it: a chat-completions URL and a request template.

use std::collections::BTreeMap;
use std::time::Duration;

use sendril_llm::{LlmProbeRequest, OllamaThink, ReasoningSwitch, WireProtocol};

use crate::config::Settings;
use crate::error::ConfigError;

/// How long an endpoint may stay silent before the call is given up (the whole run has its own
/// limit).
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(300);

/// The chat-completions URL of an OpenAI-compatible base URL, with or without `/v1` (or already
/// complete).
pub fn chat_url(base_url: &str) -> Result<String, ConfigError> {
    let bad = || ConfigError::BadUrl(base_url.to_owned());
    let base = base_url.trim().trim_end_matches('/');
    let rest = base
        .strip_prefix("http://")
        .or_else(|| base.strip_prefix("https://"))
        .ok_or_else(bad)?;
    if rest.is_empty() || rest.starts_with('/') || base.contains(char::is_whitespace) {
        return Err(bad());
    }
    if base.ends_with("/chat/completions") {
        return Ok(base.to_owned());
    }
    let base = base.strip_suffix("/v1").unwrap_or(base);
    Ok(format!("{base}/v1/chat/completions"))
}

/// The request template for `settings`; `api_key` travels as a bearer token and is never logged.
pub fn request(settings: &Settings, api_key: Option<&str>) -> Result<LlmProbeRequest, ConfigError> {
    Ok(LlmProbeRequest {
        url: chat_url(&settings.base_url)?,
        ollama_generation_url: None,
        model: settings.model.clone(),
        api_key: api_key.map(|key| format!("Bearer {key}")),
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: IDLE_TIMEOUT,
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: WireProtocol::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_url_gets_its_route_once() {
        for base in [
            "http://127.0.0.1:8001",
            "http://127.0.0.1:8001/",
            "http://127.0.0.1:8001/v1",
            "http://127.0.0.1:8001/v1/",
            "http://127.0.0.1:8001/v1/chat/completions",
        ] {
            assert_eq!(
                chat_url(base).as_deref(),
                Ok("http://127.0.0.1:8001/v1/chat/completions"),
                "{base}"
            );
        }
    }

    #[test]
    fn a_base_path_is_kept() {
        assert_eq!(
            chat_url("https://host/api/v1").as_deref(),
            Ok("https://host/api/v1/chat/completions")
        );
    }

    #[test]
    fn anything_but_an_http_address_is_refused() {
        for bad in [
            "",
            "localhost:8000",
            "ftp://x",
            "http://",
            "http:///v1",
            "http://a b",
        ] {
            assert!(chat_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_key_becomes_a_bearer_header_value() {
        let settings = Settings {
            base_url: "http://x".into(),
            model: "m".into(),
            api_key_env: None,
            native_tools: false,
            timeout: None,
            context_window: None,
            search_url: None,
            ..Default::default()
        };
        let with = request(&settings, Some("k")).expect("request");
        assert_eq!(with.api_key.as_deref(), Some("Bearer k"));
        assert!(request(&settings, None).expect("request").api_key.is_none());
    }
}
