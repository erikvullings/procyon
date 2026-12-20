//! Recorded model exchanges for offline agent tests (task 0366).
//!
//! A [`Recorder`] wraps a live [`TurnHost`] and keeps each exchange: the conversation the model was
//! sent and the reply it gave. The result is a [`Cassette`], a small versioned JSON file. A
//! [`ReplayHost`] replays one deterministically and fails when the conversation it is sent differs
//! from the recorded one, so a changed prompt, tool list or tool result is noticed, not replayed
//! silently. A cassette holds no request headers, keys or endpoint URLs, and one that contains
//! anything [`redact_secrets`] would remove is refused.

use std::path::Path;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::redact::redact_secrets;
use crate::{
    FinishReason, Message, ModelReply, NativeCall, Reasoning, TokenUsage, ToolCallRecord,
    ToolCalling, TurnHost,
};

/// The file format version written. Version 1 (turn-level exchanges only) is still read; a
/// cassette of any other version is an error, not a guess.
pub const CASSETTE_VERSION: u32 = 3;

/// The oldest version [`Cassette::from_json`] reads.
const OLDEST_VERSION: u64 = 1;

/// Longest excerpt of a differing message quoted in a mismatch.
const EXCERPT_CHARS: usize = 120;

/// One model request and its reply.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exchange {
    /// The conversation the model was sent.
    pub messages: Vec<Message>,
    /// The reply's text. Before version 3, native tool calls were written back into it as `TOOL`
    /// lines; since then they are in [`calls`](Self::calls).
    pub reply: String,
    /// Version 3: the calls a native endpoint made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<NativeCall>,
    /// Version 3: the reasoning the provider sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Reasoning>,
    /// Version 3: why the model stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<FinishReason>,
    /// Version 2, model-call cassettes: the model role the request was for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Version 2: the system prompt this request carried.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    /// Version 2: the tool list this request carried, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<serde_json::Value>,
    /// Version 2: the tokens the provider reported for the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
}

impl Exchange {
    /// The recorded reply. A cassette older than version 3 holds a native endpoint's calls as
    /// `TOOL` lines of the text; `native` says they are to be read back as calls.
    pub fn model_reply(&self, version: u32, native: bool) -> ModelReply {
        if version < 3 && native {
            let (text, calls) = crate::split_native_text(&self.reply);
            return ModelReply {
                text,
                calls,
                ..ModelReply::default()
            };
        }
        ModelReply {
            text: self.reply.clone(),
            calls: self.calls.clone(),
            reasoning: self.reasoning.clone(),
            finish: self.finish.clone().unwrap_or_default(),
        }
    }

    /// An exchange of `reply` to `messages`.
    pub fn of(messages: Vec<Message>, reply: &ModelReply) -> Self {
        Self {
            messages,
            reply: reply.text.clone(),
            calls: reply.calls.clone(),
            reasoning: reply.reasoning.clone(),
            finish: (reply.finish != FinishReason::Stop).then(|| reply.finish.clone()),
            ..Self::default()
        }
    }
}

/// What one model call sent, as a replay looks it up.
#[derive(Debug, Clone, Copy)]
pub struct RequestKey<'a> {
    /// The model role.
    pub role: &'a str,
    /// The system prompt.
    pub system_prompt: &'a str,
    /// The tool list, `None` for a request without tools.
    pub tools: Option<&'a serde_json::Value>,
    /// The conversation sent.
    pub messages: &'a [Message],
}

/// A recorded run: everything sent besides the messages, and every exchange in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cassette {
    /// [`CASSETTE_VERSION`] when written.
    pub version: u32,
    /// What the model was sent besides the messages: the system prompt, and for a native endpoint
    /// the serialised tool list (the text protocol carries its tools in the prompt). A changed
    /// tool list is a changed prompt.
    pub prompt: String,
    /// The exchanges, oldest first.
    pub exchanges: Vec<Exchange>,
    /// Version 2: whether the recorded endpoint called tools natively, so a replay builds the same
    /// requests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_tools: Option<bool>,
    /// Version 2: the context window the recorded model had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
}

/// Why a cassette could not be written or read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CassetteError {
    /// The file is of a version this build does not read.
    #[error(
        "cassette version {found} is not supported (this build reads versions 1 to {expected})"
    )]
    Version {
        /// The version in the file.
        found: u64,
        /// [`CASSETTE_VERSION`].
        expected: u32,
    },
    /// The cassette holds text that looks like a secret, so it was not written. Only the line is
    /// named: the value is never repeated.
    #[error(
        "the cassette holds a secret-looking value on line {line} of its JSON and was not written"
    )]
    Secret {
        /// The 1-based line of the pretty-printed JSON.
        line: usize,
    },
    /// The text is not a cassette.
    #[error("not a cassette: {0}")]
    Invalid(String),
    /// The file could not be read or written.
    #[error("cassette file: {0}")]
    Io(String),
}

impl Cassette {
    /// An empty cassette for `prompt`.
    pub fn new(prompt: impl Into<String>) -> Self {
        Self {
            version: CASSETTE_VERSION,
            prompt: prompt.into(),
            exchanges: Vec::new(),
            native_tools: None,
            context_window: None,
        }
    }

    /// The cassette as JSON, refused when it holds anything redaction would remove.
    pub fn to_json(&self) -> Result<String, CassetteError> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|error| CassetteError::Invalid(error.to_string()))?;
        let redacted = redact_secrets(&json);
        if redacted != json {
            // A removed block (a private key) shortens the text, so a line count that differs
            // names the first line past the shorter one.
            let line = json
                .lines()
                .zip(redacted.lines())
                .position(|(original, safe)| original != safe)
                .unwrap_or_else(|| json.lines().count().min(redacted.lines().count()));
            return Err(CassetteError::Secret { line: line + 1 });
        }
        Ok(json)
    }

    /// Reads a cassette, checking its version before anything else.
    pub fn from_json(text: &str) -> Result<Self, CassetteError> {
        let value: serde_json::Value = serde_json::from_str(text)
            .map_err(|error| CassetteError::Invalid(error.to_string()))?;
        let found = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| CassetteError::Invalid("no version field".to_owned()))?;
        if !(OLDEST_VERSION..=u64::from(CASSETTE_VERSION)).contains(&found) {
            return Err(CassetteError::Version {
                found,
                expected: CASSETTE_VERSION,
            });
        }
        serde_json::from_value(value).map_err(|error| CassetteError::Invalid(error.to_string()))
    }

    /// Writes the cassette to `path`; nothing is written when it is refused.
    pub fn write(&self, path: &Path) -> Result<(), CassetteError> {
        let json = self.to_json()?;
        std::fs::write(path, json).map_err(|error| CassetteError::Io(error.to_string()))
    }

    /// Reads the cassette at `path`.
    pub fn read(path: &Path) -> Result<Self, CassetteError> {
        let text =
            std::fs::read_to_string(path).map_err(|error| CassetteError::Io(error.to_string()))?;
        Self::from_json(&text)
    }

    /// What differs between exchange `index` as recorded and the conversation about to be sent, or
    /// `None` when they are the same. Also the check for a replaying test double.
    pub fn difference(&self, index: usize, prompt: &str, messages: &[Message]) -> Option<String> {
        let exchange = self.exchanges.get(index)?;
        if prompt != self.prompt {
            return Some(format!(
                "the system prompt changed (recorded {}, sent {})",
                excerpt(&self.prompt),
                excerpt(prompt)
            ));
        }
        if exchange.messages.len() != messages.len() {
            return Some(format!(
                "{} messages were recorded, {} are sent",
                exchange.messages.len(),
                messages.len()
            ));
        }
        exchange
            .messages
            .iter()
            .zip(messages)
            .position(|(recorded, sent)| recorded != sent)
            .map(|position| {
                format!(
                    "message {position} changed (recorded {}, sent {})",
                    excerpt(&format!("{:?}", exchange.messages[position])),
                    excerpt(&format!("{:?}", messages[position]))
                )
            })
    }

    /// The first unused exchange that sent exactly `key`, in any order. When there is none, why:
    /// where the closest recorded request of that role first differs, with an excerpt.
    pub fn find_call(&self, used: &[bool], key: &RequestKey<'_>) -> Result<usize, String> {
        let of_role: Vec<usize> = self
            .exchanges
            .iter()
            .enumerate()
            .filter(|(_, exchange)| exchange.role.as_deref() == Some(key.role))
            .map(|(index, _)| index)
            .collect();
        if of_role.is_empty() {
            return Err(format!("no exchange of role {} was recorded", key.role));
        }
        let is_used = |index: usize| used.get(index).copied().unwrap_or(false);
        let same = |index: usize| call_difference(&self.exchanges[index], key).is_none();
        if let Some(&index) = of_role
            .iter()
            .find(|&&index| !is_used(index) && same(index))
        {
            return Ok(index);
        }
        if let Some(&index) = of_role.iter().find(|&&index| same(index)) {
            return Err(format!(
                "every recorded exchange was used (this request matches exchange {index}, \
                 which was already replayed)"
            ));
        }
        let unused = || of_role.iter().copied().filter(|&index| !is_used(index));
        // The closest candidate: an unused one with the same system prompt, then any unused one.
        let closest = unused()
            .find(|&index| {
                self.exchanges[index].system_prompt.as_deref() == Some(key.system_prompt)
            })
            .or_else(|| unused().next())
            .unwrap_or(of_role[0]);
        let detail = call_difference(&self.exchanges[closest], key).unwrap_or_default();
        Err(format!(
            "no recorded exchange matches this request; closest is exchange {closest}: {detail}"
        ))
    }
}

/// Where `key` first differs from what `exchange` recorded.
fn call_difference(exchange: &Exchange, key: &RequestKey<'_>) -> Option<String> {
    let recorded_system = exchange.system_prompt.as_deref().unwrap_or_default();
    if recorded_system != key.system_prompt {
        return Some(format!(
            "the system prompt changed (recorded {}, sent {})",
            excerpt(recorded_system),
            excerpt(key.system_prompt)
        ));
    }
    if exchange.tools.as_ref() != key.tools {
        return Some(format!(
            "the tool list changed (recorded {}, sent {})",
            excerpt(&format!("{:?}", exchange.tools)),
            excerpt(&format!("{:?}", key.tools))
        ));
    }
    if exchange.messages.len() != key.messages.len() {
        return Some(format!(
            "{} messages were recorded, {} are sent",
            exchange.messages.len(),
            key.messages.len()
        ));
    }
    exchange
        .messages
        .iter()
        .zip(key.messages)
        .position(|(recorded, sent)| recorded != sent)
        .map(|position| {
            format!(
                "message {position} changed (recorded {}, sent {})",
                excerpt(&format!("{:?}", exchange.messages[position])),
                excerpt(&format!("{:?}", key.messages[position]))
            )
        })
}

fn excerpt(text: &str) -> String {
    let mut cut: String = text.chars().take(EXCERPT_CHARS).collect();
    if text.chars().count() > EXCERPT_CHARS {
        cut.push('…');
    }
    format!("{cut:?}")
}

/// Wraps a live host and records its exchanges. The loop's pushes tell it what the conversation
/// holds, so `initial` must be what the wrapped host starts with (the person's first message).
pub struct Recorder<H> {
    inner: H,
    cassette: Cassette,
    messages: Vec<Message>,
}

impl<H> Recorder<H> {
    /// Records `inner`, which starts from `initial` under the system prompt `prompt`.
    pub fn new(inner: H, prompt: impl Into<String>, initial: Vec<Message>) -> Self {
        Self {
            inner,
            cassette: Cassette::new(prompt),
            messages: initial,
        }
    }

    /// The wrapped host.
    pub fn inner(&self) -> &H {
        &self.inner
    }

    /// The wrapped host, mutably.
    pub fn inner_mut(&mut self) -> &mut H {
        &mut self.inner
    }

    /// What has been recorded so far.
    pub fn cassette(&self) -> &Cassette {
        &self.cassette
    }

    /// The recording, giving up the wrapper.
    pub fn into_cassette(self) -> Cassette {
        self.cassette
    }
}

#[async_trait]
impl<H: TurnHost> TurnHost for Recorder<H> {
    type Error = H::Error;

    async fn generate(
        &mut self,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<ModelReply, Self::Error> {
        let reply = self.inner.generate(on_delta).await?;
        self.cassette.native_tools = Some(self.inner.calling() == ToolCalling::Native);
        self.cassette
            .exchanges
            .push(Exchange::of(self.messages.clone(), &reply));
        Ok(reply)
    }

    fn calling(&self) -> ToolCalling {
        self.inner.calling()
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.messages.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning: reasoning.clone(),
        });
        self.inner.push_assistant(text, calls, reasoning);
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.messages.push(Message::result(call, text));
        self.inner.push_result(call, text);
    }

    fn push_note(&mut self, text: &str) {
        self.messages.push(Message::Note(text.to_owned()));
        self.inner.push_note(text);
    }

    fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }

    fn take_steering(&mut self) -> Vec<String> {
        let steering = self.inner.take_steering();
        self.messages
            .extend(steering.iter().cloned().map(Message::User));
        steering
    }
}

/// Why a replay stopped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReplayError {
    /// The conversation sent differs from the recorded one.
    #[error("exchange {exchange} differs from the recording: {detail}")]
    Mismatch {
        /// The 0-based exchange.
        exchange: usize,
        /// What differs.
        detail: String,
    },
    /// The turn asked for more replies than were recorded.
    #[error("the recording has no more exchanges")]
    Exhausted,
}

/// Replays a [`Cassette`] as a [`TurnHost`]: the recorded replies in order, each only if the
/// conversation matches the recorded one.
pub struct ReplayHost {
    cassette: Cassette,
    prompt: String,
    messages: Vec<Message>,
    next: usize,
}

impl ReplayHost {
    /// Replays `cassette` for a run that starts from `initial` under `prompt`; both come from the
    /// code under test, so a change to either is a mismatch.
    pub fn new(cassette: Cassette, prompt: impl Into<String>, initial: Vec<Message>) -> Self {
        Self {
            cassette,
            prompt: prompt.into(),
            messages: initial,
            next: 0,
        }
    }

    /// Whether every recorded exchange was replayed.
    pub fn is_finished(&self) -> bool {
        self.next >= self.cassette.exchanges.len()
    }
}

#[async_trait]
impl TurnHost for ReplayHost {
    type Error = ReplayError;

    async fn generate(
        &mut self,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<ModelReply, ReplayError> {
        let exchange = self.next;
        let recorded = self
            .cassette
            .exchanges
            .get(exchange)
            .ok_or(ReplayError::Exhausted)?;
        if let Some(detail) = self
            .cassette
            .difference(exchange, &self.prompt, &self.messages)
        {
            return Err(ReplayError::Mismatch { exchange, detail });
        }
        let reply =
            recorded.model_reply(self.cassette.version, self.calling() == ToolCalling::Native);
        self.next += 1;
        on_delta(&reply.text);
        Ok(reply)
    }

    fn calling(&self) -> ToolCalling {
        if self.cassette.native_tools == Some(true) {
            ToolCalling::Native
        } else {
            ToolCalling::Text
        }
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.messages.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning,
        });
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.messages.push(Message::result(call, text));
    }

    fn push_note(&mut self, text: &str) {
        self.messages.push(Message::Note(text.to_owned()));
    }

    fn is_cancelled(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests;
