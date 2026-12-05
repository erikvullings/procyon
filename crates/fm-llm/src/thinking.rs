//! Thinking-effort negotiation (tasks 0361, 0362): which parameters ask a model to think, or
//! not, in the order they are tried. Pure: the catalogue lookup and any learned entry are passed in.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::preset::LlmPreset;

/// How a local OpenAI-compatible server is asked not to emit reasoning (thinking) tokens. The
/// working variant differs per server and model, so the service learns it and remembers it on the
/// profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReasoningSwitch {
    /// `chat_template_kwargs.enable_thinking=false` and `reasoning_effort="none"`.
    Both,
    /// `chat_template_kwargs.enable_thinking=false` (vLLM, SGLang, oMLX; Qwen-style templates).
    TemplateKwargs,
    /// `reasoning_effort="none"` (LM Studio, gpt-oss style).
    EffortNone,
    /// No switch: the server rejects or ignores them.
    Plain,
}

impl ReasoningSwitch {
    /// Variants to try, most capable first, until the server accepts one.
    pub const LADDER: [Self; 4] = [
        Self::Both,
        Self::TemplateKwargs,
        Self::EffortNone,
        Self::Plain,
    ];

    /// The variant to use after this one was accepted but the model reasoned anyway.
    pub const fn after_ineffective(self) -> Self {
        match self {
            Self::TemplateKwargs => Self::EffortNone,
            Self::Both | Self::EffortNone | Self::Plain => Self::Plain,
        }
    }
}

/// How much a model should think before it answers (task 0361). The chat role stores a default;
/// a conversation may choose its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThinkingEffort {
    /// As before there was a choice: thinking off on local servers, the provider's own default in
    /// the cloud.
    #[default]
    Auto,
    /// Ask the model not to think.
    Off,
    /// Little thinking.
    Low,
    /// Moderate thinking.
    Medium,
    /// As much thinking as the model offers.
    High,
}

impl ThinkingEffort {
    /// The `reasoning_effort` / Ollama `think` level of a thinking effort.
    pub const fn level(self) -> Option<&'static str> {
        match self {
            Self::Low => Some("low"),
            Self::Medium => Some("medium"),
            Self::High => Some("high"),
            Self::Auto | Self::Off => None,
        }
    }
}

/// Which thinking effort a generation asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThinkingRequest {
    /// A background call (a summary, a name, a JSON task): [`ThinkingEffort::Auto`], so it stays
    /// fast.
    #[default]
    Background,
    /// A reply to the person: the conversation's choice, or the role's default without one.
    Conversation(Option<ThinkingEffort>),
}

impl ThinkingRequest {
    /// The effort to use when the role's default is `default`.
    pub fn effort(self, default: ThinkingEffort) -> ThinkingEffort {
        match self {
            Self::Background => ThinkingEffort::Auto,
            Self::Conversation(choice) => choice.unwrap_or(default),
        }
    }
}

/// What Ollama's `think` field carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OllamaThink {
    /// `think: false`.
    Off,
    /// `think: true`.
    On,
    /// `think: "low" | "medium" | "high"` (gpt-oss).
    Level(&'static str),
}

impl OllamaThink {
    pub(crate) fn value(self) -> Value {
        match self {
            Self::Off => Value::Bool(false),
            Self::On => Value::Bool(true),
            Self::Level(level) => Value::from(level),
        }
    }
}

/// One way of asking an endpoint for a thinking effort; [`thinking_attempts_with`] lists them in the
/// order they are tried until the endpoint accepts one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThinkingAttempt {
    /// The thinking-off switch for local OpenAI-compatible servers.
    pub switch: ReasoningSwitch,
    /// `reasoning_effort` for an OpenAI-compatible endpoint.
    pub effort: Option<&'static str>,
    /// `think` for Ollama.
    pub ollama_think: OllamaThink,
    /// A chat-template switch (`chat_template_kwargs`) and its value, for a model whose template
    /// is known ([`crate::model_thinking`]).
    pub template: Option<(&'static str, bool)>,
}

impl ThinkingAttempt {
    /// Asks for nothing an endpoint could reject.
    pub const PLAIN: Self = Self {
        switch: ReasoningSwitch::Plain,
        effort: None,
        ollama_think: OllamaThink::Off,
        template: None,
    };

    /// Only a thinking-off switch.
    pub const fn switch(switch: ReasoningSwitch) -> Self {
        Self {
            switch,
            ..Self::PLAIN
        }
    }

    /// Only a `reasoning_effort` value.
    pub const fn effort(effort: &'static str) -> Self {
        Self {
            effort: Some(effort),
            ..Self::PLAIN
        }
    }

    /// Only Ollama's `think`.
    pub const fn ollama(think: OllamaThink) -> Self {
        Self {
            ollama_think: think,
            ..Self::PLAIN
        }
    }

    /// Whether the request carries a thinking parameter an endpoint might reject.
    pub fn asks_anything(self) -> bool {
        self != Self::PLAIN
    }
}

/// What thinking negotiation needs to know about an endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThinkingEndpoint<'a> {
    /// The API dialect and server kind.
    pub preset: LlmPreset,
    /// The model the request addresses.
    pub model: &'a str,
    /// The thinking-off switch this endpoint accepted last time, tried first.
    pub reasoning_switch: Option<ReasoningSwitch>,
}

/// The ways to ask `endpoint` for `effort`, in the order they are tried; the last asks for
/// nothing the endpoint could reject. `known` is the catalogue or learned entry for the model,
/// when there is one (see [`crate::model_thinking`]): learned from its template (task 0362),
/// listed, or nothing.
pub fn thinking_attempts_with(
    endpoint: ThinkingEndpoint<'_>,
    known: Option<&crate::model_thinking::ModelThinking>,
    effort: ThinkingEffort,
) -> Vec<ThinkingAttempt> {
    if endpoint.preset == LlmPreset::Ollama {
        return ollama_attempts(endpoint.model, known, effort);
    }
    if let Some(entry) = known {
        let local = supports_reasoning_switch(endpoint.preset);
        let mut attempts = Vec::with_capacity(3);
        let first = known_attempt(entry, effort, local);
        // A family fallback shares the switch, not verified levels: try the plain level name
        // first, and keep the switch alone if the server refuses it.
        if entry.family
            && first.effort.is_none()
            && let Some(level) = effort.level()
        {
            attempts.push(ThinkingAttempt {
                effort: Some(level),
                ..first
            });
        }
        attempts.push(first);
        if first != ThinkingAttempt::PLAIN {
            attempts.push(ThinkingAttempt::PLAIN);
        }
        return attempts;
    }
    if let Some(level) = effort.level() {
        return vec![ThinkingAttempt::effort(level), ThinkingAttempt::PLAIN];
    }
    if supports_reasoning_switch(endpoint.preset) {
        // Off and Auto alike: the thinking-off switch this server took last time goes first.
        let mut attempts: Vec<ThinkingAttempt> = endpoint
            .reasoning_switch
            .into_iter()
            .map(ThinkingAttempt::switch)
            .collect();
        attempts.extend(
            ReasoningSwitch::LADDER
                .into_iter()
                .filter(|switch| Some(*switch) != endpoint.reasoning_switch)
                .map(ThinkingAttempt::switch),
        );
        return attempts;
    }
    match effort {
        // Newer OpenAI models take `none`, the first GPT-5 models `minimal`, o-series `low` at
        // the least; a model that does not reason refuses the parameter altogether.
        ThinkingEffort::Off => vec![
            ThinkingAttempt::effort("none"),
            ThinkingAttempt::effort("minimal"),
            ThinkingAttempt::effort("low"),
            ThinkingAttempt::PLAIN,
        ],
        _ => vec![ThinkingAttempt::PLAIN],
    }
}

/// Ollama: a boolean, or a level for gpt-oss (which ignores booleans). A model without the thinking
/// capability refuses `think: true`, so a listed model that never thinks is not asked to.
pub(crate) fn ollama_attempts(
    model: &str,
    known: Option<&crate::model_thinking::ModelThinking>,
    effort: ThinkingEffort,
) -> Vec<ThinkingAttempt> {
    use crate::model_thinking::ThinkingKind;
    let off = ThinkingAttempt::ollama(OllamaThink::Off);
    let Some(level) = effort.level() else {
        return vec![off];
    };
    if known.is_some_and(|entry| entry.thinking == ThinkingKind::None) {
        return vec![off];
    }
    if model.to_ascii_lowercase().contains("gpt-oss") {
        return vec![ThinkingAttempt::ollama(OllamaThink::Level(level)), off];
    }
    vec![ThinkingAttempt::ollama(OllamaThink::On), off]
}

/// The request a listed model's chat template expects for `effort`. `local` endpoints keep
/// thinking off for [`ThinkingEffort::Auto`], as they always did; elsewhere Auto asks nothing.
pub(crate) fn known_attempt(
    entry: &crate::model_thinking::ModelThinking,
    effort: ThinkingEffort,
    local: bool,
) -> ThinkingAttempt {
    use crate::model_thinking::{LevelName, ThinkingKind};
    let level = match effort {
        ThinkingEffort::Auto if local => LevelName::Off,
        ThinkingEffort::Auto => return ThinkingAttempt::PLAIN,
        ThinkingEffort::Off => LevelName::Off,
        ThinkingEffort::Low => LevelName::Low,
        ThinkingEffort::Medium => LevelName::Medium,
        ThinkingEffort::High => LevelName::High,
    };
    // Only switches and values a request may carry (checked when the list is loaded, too).
    let effort = entry
        .level(level)
        .and_then(crate::model_thinking::known_effort);
    match entry.thinking {
        ThinkingKind::None => ThinkingAttempt::PLAIN,
        ThinkingKind::Always => ThinkingAttempt {
            effort,
            ..ThinkingAttempt::PLAIN
        },
        ThinkingKind::Toggle => ThinkingAttempt {
            effort,
            template: entry
                .switch
                .as_deref()
                .and_then(crate::model_thinking::known_switch)
                .map(|name| (name, level != LevelName::Off)),
            ..ThinkingAttempt::PLAIN
        },
    }
}

/// Whether `preset` is a local OpenAI-compatible server that may take a thinking-off switch.
pub const fn supports_reasoning_switch(preset: LlmPreset) -> bool {
    matches!(
        preset,
        LlmPreset::LmStudio
            | LlmPreset::Vllm
            | LlmPreset::Sglang
            | LlmPreset::Omlx
            | LlmPreset::MlxServe
    )
}
