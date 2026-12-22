//! Where a model is asked, by protocol: the route each one adds to a base URL.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use crate::WireProtocol;

/// What a model id keeps unescaped in a URL path: its usual `-`, `.` and `_`.
const MODEL_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_');

/// `base_url` without a trailing slash and without the version segment `version`.
fn root<'a>(base_url: &'a str, version: &str) -> &'a str {
    let base = base_url.trim_end_matches('/');
    base.strip_suffix(version).unwrap_or(base)
}

/// The chat-completions URL of an OpenAI-compatible base URL, with or without `/v1`.
#[must_use]
pub fn openai_chat_url(base_url: &str) -> String {
    format!("{}/v1/chat/completions", root(base_url, "/v1"))
}

/// Ollama's native chat URL of a base URL, with or without `/v1`.
#[must_use]
pub fn ollama_chat_url(base_url: &str) -> String {
    format!("{}/api/chat", root(base_url, "/v1"))
}

/// The URL `model` is asked at by `protocol`, given the endpoint's base URL (which the caller has
/// checked to be one). Ollama is asked through [`ollama_chat_url`], which a request carries beside
/// this one.
#[must_use]
pub fn generation_url(protocol: WireProtocol, base_url: &str, model: &str) -> String {
    let base = base_url.trim_end_matches('/');
    match protocol {
        WireProtocol::AnthropicMessages if base.ends_with("/messages") => base.to_owned(),
        WireProtocol::AnthropicMessages => format!("{}/v1/messages", root(base, "/v1")),
        WireProtocol::OpenAiResponses => format!("{}/v1/responses", root(base, "/v1")),
        WireProtocol::Gemini => {
            let model = model.strip_prefix("models/").unwrap_or(model);
            format!(
                "{}/v1beta/models/{}:streamGenerateContent?alt=sse",
                root(base, "/v1beta"),
                utf8_percent_encode(model, MODEL_SEGMENT)
            )
        }
        WireProtocol::OpenAiChat | WireProtocol::Ollama => openai_chat_url(base),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_protocol_adds_its_route_once() {
        for (protocol, base, url) in [
            (
                WireProtocol::OpenAiChat,
                "http://h/v1/",
                "http://h/v1/chat/completions",
            ),
            (
                WireProtocol::AnthropicMessages,
                "https://a/v1",
                "https://a/v1/messages",
            ),
            (
                WireProtocol::OpenAiResponses,
                "https://o",
                "https://o/v1/responses",
            ),
            (
                WireProtocol::Gemini,
                "https://g/v1beta",
                "https://g/v1beta/models/m%2F..:streamGenerateContent?alt=sse",
            ),
        ] {
            assert_eq!(generation_url(protocol, base, "models/m/.."), url);
        }
        assert_eq!(ollama_chat_url("http://h/v1"), "http://h/api/chat");
    }
}
