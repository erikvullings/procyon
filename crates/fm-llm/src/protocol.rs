//! Which wire protocol a profile's endpoint speaks (task 0466).

use serde::{Deserialize, Serialize};

/// The protocol of a model endpoint. Saved profiles that predate it are `OpenAiChat`, or `Ollama`
/// for an Ollama endpoint.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireProtocol {
    /// OpenAI-compatible chat completions (also LM Studio, oMLX, vLLM, most gateways).
    #[default]
    OpenAiChat,
    /// Ollama's native `/api/chat`.
    Ollama,
    /// Anthropic Messages (`/v1/messages`): thinking blocks, prompt caching, exact usage.
    AnthropicMessages,
    /// OpenAI Responses (`/v1/responses`): reasoning items carried between steps.
    OpenAiResponses,
    /// Google Generative Language (`streamGenerateContent`).
    Gemini,
}

impl WireProtocol {
    /// The protocol a base URL names unambiguously, or `None` when the person's choice stands.
    #[must_use]
    pub fn detect(url: &str) -> Option<Self> {
        let host = url
            .split("://")
            .nth(1)?
            .split(['/', ':'])
            .next()?
            .to_ascii_lowercase();
        match host.as_str() {
            "api.anthropic.com" => Some(Self::AnthropicMessages),
            "generativelanguage.googleapis.com" => Some(Self::Gemini),
            _ => None,
        }
    }

    /// The name stored in settings.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAiChat => "openai_chat",
            Self::Ollama => "ollama",
            Self::AnthropicMessages => "anthropic_messages",
            Self::OpenAiResponses => "openai_responses",
            Self::Gemini => "gemini",
        }
    }

    /// The protocol a stored name stands for.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::OpenAiChat,
            Self::Ollama,
            Self::AnthropicMessages,
            Self::OpenAiResponses,
            Self::Gemini,
        ]
        .into_iter()
        .find(|protocol| protocol.as_str() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unambiguous_hosts_are_detected_and_names_round_trip() {
        assert_eq!(
            WireProtocol::detect("https://api.anthropic.com/v1/messages"),
            Some(WireProtocol::AnthropicMessages)
        );
        assert_eq!(
            WireProtocol::detect("https://generativelanguage.googleapis.com/v1beta/models"),
            Some(WireProtocol::Gemini)
        );
        assert_eq!(
            WireProtocol::detect("https://api.openai.com/v1/chat/completions"),
            None
        );
        assert_eq!(WireProtocol::detect("not a url"), None);
        for protocol in [
            WireProtocol::OpenAiChat,
            WireProtocol::Ollama,
            WireProtocol::AnthropicMessages,
            WireProtocol::OpenAiResponses,
            WireProtocol::Gemini,
        ] {
            assert_eq!(WireProtocol::parse(protocol.as_str()), Some(protocol));
        }
        assert_eq!(WireProtocol::parse("soap"), None);
    }
}
