//! The model's context window: what the person says, else what the endpoint reports, else a
//! conservative default, and the byte budgets a compaction works with.

use std::time::Duration;

use sendril_llm::{LlmProbeRequest, LlmProbeTransport};
use tokio_util::sync::CancellationToken;

/// The window assumed when nobody says and the endpoint does not report one, in tokens.
pub const DEFAULT_CONTEXT_WINDOW: u64 = 32_768;

/// How long asking the endpoint for its window may take.
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(5);
/// Bytes a token is taken to be when budgeting: code and JSON tokenise denser than prose, so
/// three is on the safe side of the usual four.
const BYTES_PER_TOKEN: usize = 3;
/// Tokens kept free for the model's answer.
const REPLY_ROOM_TOKENS: u64 = 1024;
/// Most bytes one side call (a summary) is given.
const MAX_SIDE_INPUT_BYTES: usize = 256 * 1024;
/// Fewest bytes one side call is given, so a tiny window still makes progress.
const MIN_SIDE_INPUT_BYTES: usize = 4 * 1024;

/// Where the window came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSource {
    /// `--context-window`, `SENDRIL_CONTEXT_WINDOW` or the config file.
    Setting,
    /// The endpoint's model list or model info.
    Endpoint,
    /// [`DEFAULT_CONTEXT_WINDOW`]: nobody said, the endpoint did not.
    Default,
}

/// The model's context window in tokens, and where that number came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextWindow {
    /// Tokens the prompt and the answer may take together.
    pub tokens: u64,
    /// Who said so.
    pub source: WindowSource,
}

impl ContextWindow {
    /// A line for the person: the size and its source.
    pub fn describe(&self) -> String {
        let source = match self.source {
            WindowSource::Setting => "as set",
            WindowSource::Endpoint => "reported by the endpoint",
            WindowSource::Default => {
                "default: the endpoint reports none, set --context-window to change it"
            }
        };
        format!("context window: {} tokens ({source})", self.tokens)
    }

    /// Bytes the conversation may take: the window less the instructions and tools every call
    /// carries (`fixed_bytes`) and room for the answer; never under a quarter of the window.
    pub fn conversation_budget(&self, fixed_bytes: usize) -> usize {
        let total = usize::try_from(self.tokens)
            .unwrap_or(usize::MAX)
            .saturating_mul(BYTES_PER_TOKEN);
        let reply = usize::try_from(REPLY_ROOM_TOKENS).unwrap_or(0) * BYTES_PER_TOKEN;
        total
            .saturating_sub(fixed_bytes)
            .saturating_sub(reply)
            .max(total / 4)
    }

    /// The most text one summary call is given: about two bytes a token of what is left once the
    /// answer and the instructions have their room.
    pub fn side_input_bytes(&self) -> usize {
        usize::try_from(self.tokens.saturating_sub(2 * REPLY_ROOM_TOKENS))
            .unwrap_or(usize::MAX)
            .saturating_mul(2)
            .clamp(MIN_SIDE_INPUT_BYTES, MAX_SIDE_INPUT_BYTES)
    }
}

/// The window of this run: `configured` when the person gave one, else what the endpoint
/// reports for the model, else [`DEFAULT_CONTEXT_WINDOW`]. A failing or slow endpoint is the
/// default, not an error: the model call that follows reports the real problem.
pub async fn context_window<T: LlmProbeTransport>(
    configured: Option<u64>,
    transport: &T,
    request: &LlmProbeRequest,
    cancellation: &CancellationToken,
) -> ContextWindow {
    if let Some(tokens) = configured {
        return ContextWindow {
            tokens,
            source: WindowSource::Setting,
        };
    }
    let reported = tokio::time::timeout(
        DISCOVERY_TIMEOUT,
        transport.discover_model_limits(request, cancellation),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .and_then(|limits| limits.context_window)
    .filter(|tokens| *tokens > 0);
    match reported {
        Some(tokens) => ContextWindow {
            tokens: u64::from(tokens),
            source: WindowSource::Endpoint,
        },
        None => ContextWindow {
            tokens: DEFAULT_CONTEXT_WINDOW,
            source: WindowSource::Default,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use sendril_llm::LlmModelLimits;

    use super::*;
    use crate::testing::Playback;

    fn request() -> LlmProbeRequest {
        crate::endpoint::request(
            &crate::config::Settings {
                base_url: "http://127.0.0.1:1".into(),
                model: "m".into(),
                api_key_env: None,
                native_tools: false,
                timeout: None,
                context_window: None,
                search_url: None,
                ..Default::default()
            },
            None,
        )
        .expect("request")
    }

    async fn window(configured: Option<u64>, limits: Option<u32>) -> ContextWindow {
        let transport = Playback::new(Vec::new(), Arc::new(Mutex::new(Vec::new()))).with_limits(
            LlmModelLimits {
                context_window: limits,
                maximum_answer_tokens: None,
            },
        );
        context_window(
            configured,
            &transport,
            &request(),
            &CancellationToken::new(),
        )
        .await
    }

    #[tokio::test]
    async fn a_given_window_wins_over_the_endpoint() {
        let window = window(Some(4096), Some(131_072)).await;
        assert_eq!(
            (window.tokens, window.source),
            (4096, WindowSource::Setting)
        );
    }

    #[tokio::test]
    async fn without_a_setting_the_endpoint_report_is_used() {
        let window = window(None, Some(40_960)).await;
        assert_eq!(
            (window.tokens, window.source),
            (40_960, WindowSource::Endpoint)
        );
        assert!(window.describe().contains("reported by the endpoint"));
    }

    #[tokio::test]
    async fn without_either_the_conservative_default_applies_and_is_said() {
        for reported in [None, Some(0)] {
            let window = window(None, reported).await;
            assert_eq!(window.tokens, DEFAULT_CONTEXT_WINDOW);
            assert_eq!(window.source, WindowSource::Default);
            assert!(
                window.describe().contains("default"),
                "{}",
                window.describe()
            );
        }
    }

    #[test]
    fn the_budget_leaves_room_for_the_instructions_and_the_answer_but_never_vanishes() {
        let window = ContextWindow {
            tokens: 8192,
            source: WindowSource::Setting,
        };
        assert_eq!(window.conversation_budget(0), 8192 * 3 - 1024 * 3);
        assert_eq!(
            window.conversation_budget(10_000),
            8192 * 3 - 1024 * 3 - 10_000
        );
        // A prompt bigger than the window still leaves a quarter of it for the conversation.
        assert_eq!(window.conversation_budget(1_000_000), 8192 * 3 / 4);
    }

    #[test]
    fn a_summary_call_is_given_what_fits_between_the_limits() {
        let tiny = ContextWindow {
            tokens: 1024,
            source: WindowSource::Setting,
        };
        assert_eq!(tiny.side_input_bytes(), MIN_SIDE_INPUT_BYTES);
        let big = ContextWindow {
            tokens: 1_000_000,
            source: WindowSource::Endpoint,
        };
        assert_eq!(big.side_input_bytes(), MAX_SIDE_INPUT_BYTES);
        let mid = ContextWindow {
            tokens: 8192,
            source: WindowSource::Endpoint,
        };
        assert_eq!(mid.side_input_bytes(), (8192 - 2048) * 2);
    }
}
