//! The [`LlmProbeTransport`] seam and its reqwest implementation: bounded, cancellable,
//! streamed requests to OpenAI-compatible and Ollama endpoints.

use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use sendril_agent::FinishReason;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::error::LlmError;
use crate::protocol::{NativeProtocol, WireProtocol};
use crate::request::*;
use crate::retry::{Failure, Retries};
use crate::wire::REASONING_FIELDS;
use crate::wire::*;

/// Most bytes of one raw response body (server-sent events carry far more JSON than text). Only a
/// runaway generation reaches it; it replaces an answer-token cap as the guard against one.
/// The prompt of a connection test: the shortest one a model answers.
pub const TEST_PROMPT: &str = "Reply with OK.";

pub(crate) const MAX_STREAM_BODY_BYTES: usize = 64 * 1024 * 1024;

/// One fragment of a reply as it arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamPiece<'a> {
    /// The answer.
    Text(&'a str),
    /// What the model reasons before it.
    Reasoning(&'a str),
    /// The arguments of a tool call it is writing. Gemini and Ollama send a call whole, so they
    /// report none.
    ToolInput(&'a str),
}

#[async_trait]
/// Sends requests to a model endpoint. [`ReqwestLlmProbeTransport`] is the real one; tests
/// substitute fakes.
pub trait LlmProbeTransport: Send + Sync {
    /// The chat template an oMLX server on this machine uses for `request.model` (task 0362):
    /// read from the model's folder, which `/v1/models/status` names. `None` for other servers
    /// or when the template cannot be found.
    async fn chat_template(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Option<String>, LlmError> {
        Ok(None)
    }

    /// The model's advertised context window and answer limit; empty when not disclosed.
    async fn discover_model_limits(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<LlmModelLimits, LlmError> {
        Ok(LlmModelLimits::default())
    }

    /// A short GET of `url` when looking for model servers on this machine (task 0407): no proxy,
    /// no redirects, `timeout` for the whole request. The body when the server answers with a
    /// success status; `None` when nothing listens, it refuses, answers late or too much. A
    /// transport without HTTP finds nothing.
    async fn probe_local(
        &self,
        _url: &str,
        _timeout: Duration,
        _cancellation: &CancellationToken,
    ) -> Option<Vec<u8>> {
        None
    }

    /// What the model takes beyond text (Ollama reports this per model).
    async fn model_capabilities(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<LlmModelCapabilities, LlmError> {
        Ok(LlmModelCapabilities::default())
    }

    /// The models the endpoint serves; `None` when it has no model list.
    async fn discover_models(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<Option<Vec<String>>, LlmError>;

    /// A minimal streamed chat request, for a connection test.
    async fn stream_chat(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<LlmProbeResponse, LlmError>;

    /// Streams a bounded generation request and returns only validated content.
    async fn generate_chat(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<String, LlmError>;

    /// Like [`Self::generate_chat`], but honours `request.reasoning_switch` and reports whether the
    /// server rejected it or the model reasoned anyway. Transports without such a switch need not
    /// override this.
    async fn generate_chat_adaptive(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, LlmError> {
        let native = !generation.tools.is_empty();
        self.generate_chat(request, generation, cancellation)
            .await
            .map(|text| {
                // A transport that only has text (a test fake) wrote the calls it was offered as
                // `TOOL` lines; they are the calls.
                let (text, calls) = if native {
                    sendril_agent::protocol::split_native_text(&text)
                } else {
                    (text, Vec::new())
                };
                ChatOutcome::Generated {
                    text,
                    calls,
                    reasoning: None,
                    finish: sendril_agent::FinishReason::Stop,
                    reasoning_seen: false,
                    usage: None,
                }
            })
    }

    /// Like [`Self::generate_chat_streamed`], but reports the model's reasoning too, apart from
    /// the answer. A transport that cannot read it incrementally reports it once, after the reply.
    async fn generate_chat_pieces(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
        on_piece: &mut (dyn for<'a> FnMut(StreamPiece<'a>) + Send),
    ) -> Result<ChatOutcome, LlmError> {
        let outcome = self
            .generate_chat_streamed(request, generation, cancellation, &mut |text: &str| {
                on_piece(StreamPiece::Text(text));
            })
            .await?;
        report_reasoning(&outcome, on_piece);
        Ok(outcome)
    }

    /// Like [`Self::generate_chat_adaptive`], but reports each content fragment through
    /// `on_delta` as it arrives. Transports that cannot read incrementally report the whole text
    /// once.
    async fn generate_chat_streamed(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<ChatOutcome, LlmError> {
        let outcome = self
            .generate_chat_adaptive(request, generation, cancellation)
            .await?;
        if let ChatOutcome::Generated { text, .. } = &outcome {
            on_delta(text);
        }
        Ok(outcome)
    }
}

/// Reqwest implementation used by real hosts.
pub struct ReqwestLlmProbeTransport {
    client: reqwest::Client,
    /// For [`LlmProbeTransport::probe_local`]: no proxy and no redirects, so a probe of a loopback
    /// port can neither leave the machine nor be sent elsewhere.
    local_client: reqwest::Client,
}

impl ReqwestLlmProbeTransport {
    #[must_use]
    /// A client that follows redirects only within the configured origin.
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::custom(|attempt| {
                    // Host consent applies to the configured origin, including after redirects.
                    if attempt.previous().len() >= 10 {
                        attempt.error("too many model endpoint redirects")
                    } else if attempt
                        .previous()
                        .first()
                        .is_some_and(|origin| origin.origin() == attempt.url().origin())
                    {
                        attempt.follow()
                    } else {
                        attempt.stop()
                    }
                }))
                .build()
                .expect("initialize model endpoint client"),
            local_client: reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("initialize local discovery client"),
        }
    }

    pub(crate) fn request(
        &self,
        method: reqwest::Method,
        request: &LlmProbeRequest,
        url: &str,
    ) -> reqwest::RequestBuilder {
        self.request_with_timeout(method, request, url, request.timeout)
    }

    /// One Ollama generation. A request asking to think that Ollama refuses (a model without the
    /// thinking capability) is [`ChatOutcome::Rejected`], so the caller can ask without.
    async fn generate_ollama(
        &self,
        request: &LlmProbeRequest,
        url: &str,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, LlmError> {
        let body = ollama_generation_body(request, generation);
        let mut retries = Retries::new();
        loop {
            match self.ollama_attempt(request, url, &body, cancellation).await {
                Ok(outcome) => return Ok(outcome),
                Err(failure) => retries.after(failure, false, cancellation).await?,
            }
        }
    }

    async fn ollama_attempt(
        &self,
        request: &LlmProbeRequest,
        url: &str,
        body: &serde_json::Value,
        cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, Failure> {
        let response = send_generation(
            self.generation_request(reqwest::Method::POST, request, url)
                .json(body),
            request,
            cancellation,
        )
        .await?;
        if request.asks_thinking() && matches!(response.status().as_u16(), 400 | 422 | 500) {
            return Ok(ChatOutcome::Rejected);
        }
        let response = refused_generation(response).await?;
        let bytes = read_bounded_body(response, cancellation).await?;
        let reply = match parse_ollama_reply(&bytes) {
            Ok(reply) => reply,
            // A thinking model can spend the whole reply on its reasoning and leave the answer
            // empty; asking again without thinking gives it an answer.
            Err(LlmError::MalformedResponse) if request.asks_thinking() => {
                return Ok(ChatOutcome::Rejected);
            }
            Err(error) => return Err(error.into()),
        };
        let usage = reply.usage;
        let reply = keep_reply(reply);
        Ok(ChatOutcome::Generated {
            text: reply.text,
            calls: reply.calls,
            reasoning: reply.reasoning,
            finish: reply.finish,
            reasoning_seen: false,
            usage,
        })
    }

    /// A generation request: its total wait is capped far above the idle timeout, because a local
    /// model may take minutes to load and a reply may stream for a long time. Waits are enforced by
    /// [`send_generation`] and [`read_streamed_body`] instead.
    fn generation_request(
        &self,
        method: reqwest::Method,
        request: &LlmProbeRequest,
        url: &str,
    ) -> reqwest::RequestBuilder {
        self.request_with_timeout(method, request, url, GENERATION_MAX_WAIT)
    }

    fn request_with_timeout(
        &self,
        method: reqwest::Method,
        request: &LlmProbeRequest,
        url: &str,
        timeout: Duration,
    ) -> reqwest::RequestBuilder {
        let mut builder = self.client.request(method, url).timeout(timeout);
        if let Some(key) = &request.api_key {
            builder = builder.header(request.api_key_header, key);
        }
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        builder
    }
}

impl Default for ReqwestLlmProbeTransport {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl LlmProbeTransport for ReqwestLlmProbeTransport {
    async fn probe_local(
        &self,
        url: &str,
        timeout: Duration,
        cancellation: &CancellationToken,
    ) -> Option<Vec<u8>> {
        let response = self
            .local_client
            .get(url)
            .timeout(timeout)
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        read_bounded_body(response, cancellation).await.ok()
    }

    async fn discover_model_limits(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<LlmModelLimits, LlmError> {
        let (url, method) = if let Some(chat_url) = &request.ollama_generation_url {
            let base = chat_url
                .strip_suffix("/api/chat")
                .ok_or(LlmError::InvalidConfiguration)?;
            (format!("{base}/api/show"), reqwest::Method::POST)
        } else {
            let Some(url) = models_url(&request.url) else {
                return Ok(LlmModelLimits::default());
            };
            (url, reqwest::Method::GET)
        };
        let mut builder = self.request(method.clone(), request, &url);
        if method == reqwest::Method::POST {
            builder = builder.json(&json!({ "model": request.model }));
        }
        let response = tokio::select! {
            () = cancellation.cancelled() => return Err(LlmError::Cancelled),
            response = builder.send() => response.map_err(map_reqwest)?
        };
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(LlmModelLimits::default());
        }
        classify_http_status(response.status().as_u16())?;
        let body = read_bounded_body(response, cancellation).await?;
        let value: Value =
            serde_json::from_slice(&body).map_err(|_| LlmError::MalformedResponse)?;
        Ok(if method == reqwest::Method::POST {
            parse_ollama_model_limits(&value)
        } else {
            parse_openai_model_limits(&value, &request.model)
        })
    }

    async fn model_capabilities(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<LlmModelCapabilities, LlmError> {
        let Some(chat_url) = &request.ollama_generation_url else {
            return Ok(LlmModelCapabilities::default());
        };
        let Some(base_url) = chat_url.strip_suffix("/api/chat") else {
            return Err(LlmError::InvalidConfiguration);
        };
        let response = tokio::select! {
            () = cancellation.cancelled() => return Err(LlmError::Cancelled),
            response = self
                .request(reqwest::Method::POST, request, &format!("{base_url}/api/show"))
                .json(&json!({ "model": request.model }))
                .send() => {
                response.map_err(map_reqwest)?
            }
        };
        classify_http_status(response.status().as_u16())?;
        let body = read_bounded_body(response, cancellation).await?;
        parse_ollama_model_capabilities(&body)
    }

    async fn chat_template(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<Option<String>, LlmError> {
        let Some(url) = models_url(&request.url).map(|models| format!("{models}/status")) else {
            return Ok(None);
        };
        let response = tokio::select! {
            () = cancellation.cancelled() => return Err(LlmError::Cancelled),
            response = self.request(reqwest::Method::GET, request, &url).send() => {
                response.map_err(map_reqwest)?
            }
        };
        if !response.status().is_success() {
            return Ok(None);
        }
        let body = read_bounded_body(response, cancellation).await?;
        let Some(folder) = model_folder(&body, &request.model) else {
            return Ok(None);
        };
        Ok(read_chat_template(&folder).await)
    }

    async fn discover_models(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<Option<Vec<String>>, LlmError> {
        let Some(url) = models_list_url(request.protocol, &request.url) else {
            return Ok(None);
        };
        let response = tokio::select! {
            () = cancellation.cancelled() => return Err(LlmError::Cancelled),
            response = native_headers(
                self.request(reqwest::Method::GET, request, &url),
                request.protocol.native(),
            )
            .send() => {
                response.map_err(map_reqwest)?
            }
        };
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        classify_http_status(response.status().as_u16())?;
        let body = read_bounded_body(response, cancellation).await?;
        let value: Value =
            serde_json::from_slice(&body).map_err(|_| LlmError::MalformedResponse)?;
        let models = model_list_ids(request.protocol, &value).ok_or(LlmError::MalformedResponse)?;
        Ok(Some(models))
    }

    async fn stream_chat(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<LlmProbeResponse, LlmError> {
        let body = json!({
            "model": request.model,
            "messages": [{"role": "user", "content": TEST_PROMPT}],
            "stream": true,
            "max_tokens": 1,
            "temperature": 0,
        });
        let response = tokio::select! {
            () = cancellation.cancelled() => return Err(LlmError::Cancelled),
            response = self.request(reqwest::Method::POST, request, &request.url).json(&body).send() => {
                response.map_err(map_reqwest)?
            }
        };
        let status = response.status().as_u16();
        classify_http_status(status)?;
        let bytes = read_bounded_body(response, cancellation).await?;
        Ok(LlmProbeResponse {
            status,
            body: bytes,
        })
    }

    async fn generate_chat(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<String, LlmError> {
        if let Some(url) = &request.ollama_generation_url {
            return match self
                .generate_ollama(request, url, generation, cancellation)
                .await?
            {
                ChatOutcome::Generated {
                    finish: FinishReason::Length,
                    ..
                } => Err(LlmError::ReplyCutOff),
                ChatOutcome::Generated { text, .. } => Ok(text),
                ChatOutcome::Rejected => Err(LlmError::Transport),
            };
        }
        match self
            .generate_chat_adaptive(request, generation, cancellation)
            .await?
        {
            ChatOutcome::Generated {
                finish: FinishReason::Length,
                ..
            } => Err(LlmError::ReplyCutOff),
            ChatOutcome::Generated { text, .. } => Ok(text),
            ChatOutcome::Rejected => Err(LlmError::Transport),
        }
    }

    async fn generate_chat_adaptive(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, LlmError> {
        self.generate_chat_streamed(request, generation, cancellation, &mut |_| {})
            .await
    }

    async fn generate_chat_streamed(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<ChatOutcome, LlmError> {
        self.generate_chat_pieces(request, generation, cancellation, &mut |piece| {
            if let StreamPiece::Text(text) = piece {
                on_delta(text);
            }
        })
        .await
    }

    async fn generate_chat_pieces(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
        on_piece: &mut (dyn for<'a> FnMut(StreamPiece<'a>) + Send),
    ) -> Result<ChatOutcome, LlmError> {
        if let Some(url) = &request.ollama_generation_url {
            let outcome = self
                .generate_ollama(request, url, generation, cancellation)
                .await?;
            report_reasoning(&outcome, on_piece);
            if let ChatOutcome::Generated { text, .. } = &outcome {
                on_piece(StreamPiece::Text(text));
            }
            return Ok(outcome);
        }
        if let Some(native) = request.protocol.native() {
            let body = native_body(native, request, generation);
            let mut retries = Retries::new();
            loop {
                let mut shown = false;
                let attempt = self
                    .native_attempt(
                        native,
                        request,
                        &body,
                        cancellation,
                        &mut |piece: StreamPiece<'_>| {
                            // Only shown answer text limits how often a broken stream is retried.
                            shown |= matches!(piece, StreamPiece::Text(_));
                            on_piece(piece);
                        },
                    )
                    .await;
                match attempt {
                    Ok(outcome) => return Ok(outcome),
                    Err(failure) => retries.after(failure, shown, cancellation).await?,
                }
            }
        }
        let body = openai_generation_body(request, generation, request.reasoning_switch);
        let mut retries = Retries::new();
        loop {
            let mut shown = false;
            let attempt = self
                .openai_attempt(request, &body, cancellation, &mut |piece: StreamPiece<
                    '_,
                >| {
                    shown |= matches!(piece, StreamPiece::Text(_));
                    on_piece(piece);
                })
                .await;
            match attempt {
                Ok(outcome) => return Ok(outcome),
                Err(failure) => retries.after(failure, shown, cancellation).await?,
            }
        }
    }
}

impl ReqwestLlmProbeTransport {
    /// One request of a streamed generation in a vendor protocol (task 0466): Anthropic Messages,
    /// OpenAI Responses or Gemini.
    async fn native_attempt(
        &self,
        native: NativeProtocol,
        request: &LlmProbeRequest,
        body: &serde_json::Value,
        cancellation: &CancellationToken,
        on_piece: &mut (dyn for<'a> FnMut(StreamPiece<'a>) + Send),
    ) -> Result<ChatOutcome, Failure> {
        let response = send_generation(
            native_headers(
                self.generation_request(reqwest::Method::POST, request, &request.url),
                Some(native),
            )
            .json(body),
            request,
            cancellation,
        )
        .await?;
        let status = response.status().as_u16();
        if request.asks_thinking() && matches!(status, 400 | 422) {
            return Ok(ChatOutcome::Rejected);
        }
        let response = refused_generation(response).await?;
        let bytes = match read_stream(
            response,
            request.protocol,
            cancellation,
            request.timeout,
            on_piece,
        )
        .await
        {
            Ok(bytes) => bytes,
            Err((error, started)) => return Err(stream_failure(error, started)),
        };
        let reply = parse_native(native, &bytes)?;
        let usage = reply.usage;
        let reasoning_seen = reply.reasoning_seen;
        let reply = keep_reply(reply);
        Ok(ChatOutcome::Generated {
            text: reply.text,
            calls: reply.calls,
            reasoning: reply.reasoning,
            finish: reply.finish,
            reasoning_seen,
            usage,
        })
    }

    /// One request of a streamed OpenAI-compatible generation.
    async fn openai_attempt(
        &self,
        request: &LlmProbeRequest,
        body: &serde_json::Value,
        cancellation: &CancellationToken,
        on_piece: &mut (dyn for<'a> FnMut(StreamPiece<'a>) + Send),
    ) -> Result<ChatOutcome, Failure> {
        let response = send_generation(
            self.generation_request(reqwest::Method::POST, request, &request.url)
                .json(body),
            request,
            cancellation,
        )
        .await?;
        let status = response.status().as_u16();
        if request.asks_thinking() && matches!(status, 400 | 422 | 500) {
            return Ok(ChatOutcome::Rejected);
        }
        let response = refused_generation(response).await?;
        let bytes = match read_stream(
            response,
            request.protocol,
            cancellation,
            request.timeout,
            on_piece,
        )
        .await
        {
            Ok(bytes) => bytes,
            Err((error, started)) => return Err(stream_failure(error, started)),
        };
        let reply = parse_streaming_chat_detailed(&bytes)?;
        let reasoning_seen = reply.reasoning_seen;
        let usage = reply.usage;
        let reply = keep_reply(reply);
        Ok(ChatOutcome::Generated {
            text: reply.text,
            calls: reply.calls,
            reasoning: reply.reasoning,
            finish: reply.finish,
            reasoning_seen,
            usage,
        })
    }
}

/// How a stream that failed is classified: one that broke or stalled after it began may be asked
/// again; a wait for the first chunk that ran out, a cancellation or a malformed body may not.
fn stream_failure(error: LlmError, started: bool) -> Failure {
    match error {
        LlmError::Transport | LlmError::Timeout if started => Failure::stream(error),
        error => Failure::fatal(error),
    }
}

/// Reads a response body, failing beyond the size bound or on cancellation.
pub async fn read_bounded_body(
    response: reqwest::Response,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, LlmError> {
    read_streamed_body(
        response,
        WireProtocol::default(),
        cancellation,
        GENERATION_MAX_WAIT,
        &mut |_| {},
    )
    .await
}

/// Longest total wait for one generation request; the first reply and each streamed chunk have
/// their own, shorter limits.
pub(crate) const GENERATION_MAX_WAIT: Duration = Duration::from_secs(2 * 60 * 60);

/// Least time to wait for the first byte of a reply, so a model that is still loading gets time.
pub const FIRST_REPLY_MIN_WAIT: Duration = Duration::from_secs(300);

/// Sends a generation request. The first reply may take as long as a model load needs; after that
/// the stream is limited by its idle timeout, not by its total length.
pub(crate) async fn send_generation(
    builder: reqwest::RequestBuilder,
    request: &LlmProbeRequest,
    cancellation: &CancellationToken,
) -> Result<reqwest::Response, Failure> {
    let first_reply = request.timeout.max(FIRST_REPLY_MIN_WAIT);
    tokio::select! {
        () = cancellation.cancelled() => Err(Failure::fatal(LlmError::Cancelled)),
        sent = tokio::time::timeout(first_reply, builder.send()) => match sent {
            Ok(Ok(response)) => Ok(response),
            // Nothing reached the server, so asking again cannot repeat anything. A refused
            // certificate will not get better.
            Ok(Err(error)) if error.is_connect() && map_reqwest_ref(&error) != LlmError::Tls => {
                Err(Failure::connect(LlmError::Transport))
            }
            Ok(Err(error)) => Err(Failure::fatal(map_reqwest(error))),
            Err(_) => Err(Failure::fatal(LlmError::Timeout)),
        },
    }
}

fn map_reqwest_ref(error: &reqwest::Error) -> LlmError {
    if error.is_connect()
        && std::error::Error::source(error)
            .is_some_and(|source| source.to_string().to_ascii_lowercase().contains("tls"))
    {
        LlmError::Tls
    } else {
        LlmError::Transport
    }
}

/// Reads a bounded response body and reports the content fragments of its `data:` events as they
/// complete. The whole body is still returned for the strict final parse.
pub(crate) async fn read_streamed_body(
    response: reqwest::Response,
    protocol: WireProtocol,
    cancellation: &CancellationToken,
    idle: Duration,
    on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
) -> Result<Vec<u8>, LlmError> {
    read_stream(response, protocol, cancellation, idle, &mut |piece| {
        if let StreamPiece::Text(text) = piece {
            on_delta(text);
        }
    })
    .await
    .map_err(|(error, _)| error)
}

/// [`read_streamed_body`], reporting with a failure whether any chunk had arrived by then.
pub(crate) async fn read_stream(
    response: reqwest::Response,
    protocol: WireProtocol,
    cancellation: &CancellationToken,
    idle: Duration,
    on_piece: &mut (dyn for<'a> FnMut(StreamPiece<'a>) + Send),
) -> Result<Vec<u8>, (LlmError, bool)> {
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    let mut events = StreamedContent {
        pending: Vec::new(),
        protocol,
        on_piece,
    };
    loop {
        // A chunk must arrive within the idle time; a stream that keeps arriving may run on. Until
        // the first chunk the first-reply wait applies: a server may send its headers at once and
        // then read a long prompt for minutes before the first token.
        let wait = if bytes.is_empty() {
            idle.max(FIRST_REPLY_MIN_WAIT)
        } else {
            idle
        };
        let next = tokio::select! {
            () = cancellation.cancelled() => return Err((LlmError::Cancelled, !bytes.is_empty())),
            next = tokio::time::timeout(wait, stream.next()) => {
                next.map_err(|_| (LlmError::Timeout, !bytes.is_empty()))?
            }
        };
        let Some(chunk) = next else {
            // A final line without its newline still counts.
            events.push(b"\n");
            return Ok(bytes);
        };
        let chunk = chunk.map_err(|error| (map_reqwest(error), !bytes.is_empty()))?;
        if bytes.len().saturating_add(chunk.len()) > MAX_STREAM_BODY_BYTES {
            return Err((LlmError::MalformedResponse, true));
        }
        events.push(&chunk);
        bytes.extend_from_slice(&chunk);
    }
}

/// Splits streamed SSE bytes into lines and reports each `choices[].delta.content` fragment.
/// Lines that do not parse are skipped here; the strict parse of the whole body decides validity.
pub(crate) struct StreamedContent<'a> {
    pub(crate) pending: Vec<u8>,
    /// Which protocol's lines these are; each has its own place for the text fragment.
    pub(crate) protocol: WireProtocol,
    pub(crate) on_piece: &'a mut (dyn for<'b> FnMut(StreamPiece<'b>) + Send),
}

impl StreamedContent<'_> {
    pub(crate) fn push(&mut self, chunk: &[u8]) {
        self.pending.extend_from_slice(chunk);
        while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            if let Ok(line) = std::str::from_utf8(&line) {
                self.report(line);
            }
        }
    }

    fn report(&mut self, line: &str) {
        if let Some(native) = self.protocol.native() {
            if let Some(fragment) = native_reasoning(native, line) {
                (self.on_piece)(StreamPiece::Reasoning(&fragment));
            }
            if let Some(fragment) = native_fragment(native, line) {
                (self.on_piece)(StreamPiece::Text(&fragment));
            }
            if let Some(fragment) = native_tool_input(native, line) {
                (self.on_piece)(StreamPiece::ToolInput(&fragment));
            }
            return;
        }
        let Some(data) = line.trim().strip_prefix("data:") else {
            return;
        };
        let Ok(value) = serde_json::from_str::<Value>(data.trim()) else {
            return;
        };
        let deltas = value
            .get("choices")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|choice| choice.get("delta"));
        for delta in deltas {
            let reasoning = REASONING_FIELDS
                .iter()
                .find_map(|field| delta.get(field)?.as_str());
            if let Some(fragment) = reasoning.filter(|fragment| !fragment.is_empty()) {
                (self.on_piece)(StreamPiece::Reasoning(fragment));
            }
            let content = delta.get("content").and_then(Value::as_str);
            if let Some(fragment) = content.filter(|fragment| !fragment.is_empty()) {
                (self.on_piece)(StreamPiece::Text(fragment));
            }
            let calls = delta.get("tool_calls").and_then(Value::as_array);
            for call in calls.into_iter().flatten() {
                let arguments = call
                    .get("function")
                    .and_then(|function| function.get("arguments"))
                    .and_then(Value::as_str);
                if let Some(fragment) = arguments.filter(|fragment| !fragment.is_empty()) {
                    (self.on_piece)(StreamPiece::ToolInput(fragment));
                }
            }
        }
    }
}

/// The request body of a vendor protocol.
fn native_body(
    native: NativeProtocol,
    request: &LlmProbeRequest,
    generation: &LlmChatGeneration,
) -> serde_json::Value {
    match native {
        NativeProtocol::Responses => {
            crate::wire_responses::responses_generation_body(request, generation)
        }
        NativeProtocol::Gemini => crate::wire_gemini::gemini_generation_body(request, generation),
        NativeProtocol::Anthropic => {
            crate::wire_anthropic::anthropic_generation_body(request, generation)
        }
    }
}

/// The headers only a vendor protocol needs; none for a protocol without a vendor wire.
fn native_headers(
    builder: reqwest::RequestBuilder,
    native: Option<NativeProtocol>,
) -> reqwest::RequestBuilder {
    match native {
        Some(NativeProtocol::Anthropic) => builder.header(
            "anthropic-version",
            crate::wire_anthropic::ANTHROPIC_VERSION,
        ),
        Some(NativeProtocol::Responses | NativeProtocol::Gemini) | None => builder,
    }
}

/// Parses the streamed reply of a vendor protocol.
fn parse_native(native: NativeProtocol, bytes: &[u8]) -> Result<crate::wire::ParsedReply, Failure> {
    match native {
        NativeProtocol::Responses => crate::wire_responses::parse_responses_stream(bytes),
        NativeProtocol::Gemini => crate::wire_gemini::parse_gemini_stream(bytes),
        NativeProtocol::Anthropic => crate::wire_anthropic::parse_anthropic_stream(bytes),
    }
}

/// The reasoning fragment a streamed line of a vendor protocol carries.
fn native_reasoning(native: NativeProtocol, line: &str) -> Option<String> {
    match native {
        NativeProtocol::Responses => crate::wire_responses::responses_reasoning(line),
        NativeProtocol::Gemini => crate::wire_gemini::gemini_reasoning(line),
        NativeProtocol::Anthropic => crate::wire_anthropic::anthropic_reasoning(line),
    }
}

/// Reports the reasoning of a finished reply, for transports that did not see it arrive.
fn report_reasoning(
    outcome: &ChatOutcome,
    on_piece: &mut (dyn for<'a> FnMut(StreamPiece<'a>) + Send),
) {
    if let ChatOutcome::Generated {
        reasoning: Some(reasoning),
        ..
    } = outcome
        && !reasoning.text.is_empty()
    {
        on_piece(StreamPiece::Reasoning(&reasoning.text));
    }
}

/// The fragment of a tool call's arguments a streamed line of a vendor protocol carries.
fn native_tool_input(native: NativeProtocol, line: &str) -> Option<String> {
    match native {
        NativeProtocol::Responses => crate::wire_responses::responses_tool_input(line),
        NativeProtocol::Gemini => None,
        NativeProtocol::Anthropic => crate::wire_anthropic::anthropic_tool_input(line),
    }
}

/// The text fragment a streamed line of a vendor protocol carries, for live display.
fn native_fragment(native: NativeProtocol, line: &str) -> Option<String> {
    match native {
        NativeProtocol::Responses => crate::wire_responses::responses_fragment(line),
        NativeProtocol::Gemini => crate::wire_gemini::gemini_fragment(line),
        NativeProtocol::Anthropic => crate::wire_anthropic::anthropic_fragment(line),
    }
}
