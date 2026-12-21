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

    /// The vendor protocol of its own, when this is one: these three have their own request body,
    /// headers and stream, where the others share the OpenAI chat shape (or Ollama's own path).
    /// Matching on the result is exhaustive, so a new protocol cannot fall into another's code.
    #[must_use]
    pub(crate) fn native(self) -> Option<NativeProtocol> {
        match self {
            Self::AnthropicMessages => Some(NativeProtocol::Anthropic),
            Self::OpenAiResponses => Some(NativeProtocol::Responses),
            Self::Gemini => Some(NativeProtocol::Gemini),
            Self::OpenAiChat | Self::Ollama => None,
        }
    }

    /// The header only this protocol takes the API key in, carrying the bare key; `None` when the
    /// key goes in `Authorization: Bearer` (or in a provider's own header, such as Azure's).
    #[must_use]
    pub fn key_header(self) -> Option<&'static str> {
        match self {
            Self::AnthropicMessages => Some("x-api-key"),
            Self::Gemini => Some("x-goog-api-key"),
            Self::OpenAiChat | Self::Ollama | Self::OpenAiResponses => None,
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

/// A vendor protocol with its own request body, headers and stream (see [`WireProtocol::native`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativeProtocol {
    /// Anthropic Messages.
    Anthropic,
    /// OpenAI Responses.
    Responses,
    /// Google Generative Language.
    Gemini,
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
        assert_eq!(
            WireProtocol::AnthropicMessages.key_header(),
            Some("x-api-key")
        );
        assert_eq!(WireProtocol::Gemini.key_header(), Some("x-goog-api-key"));
        assert_eq!(WireProtocol::OpenAiResponses.key_header(), None);
        assert!(WireProtocol::Ollama.native().is_none());
        assert_eq!(WireProtocol::Gemini.native(), Some(NativeProtocol::Gemini));
    }
}
