//! The streamable HTTP transport: each message is a POST to the server's one endpoint, answered
//! either with JSON or with an event stream that carries the answer. A session id the server hands
//! out on `initialize` goes with every later request. A background GET stream, where the server
//! supports it, delivers notifications such as `tools/list_changed`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::PROTOCOL_VERSION;
use crate::error::McpError;
use crate::jsonrpc::{self, Incoming};
use crate::sse::SseParser;
use crate::transport::{ServerNotification, Transport};

const SESSION_HEADER: &str = "mcp-session-id";
/// Times the notification stream is reopened after it ends.
const MAX_LISTENER_RECONNECTS: u32 = 5;
/// Longest error body read from a failed request, in bytes.
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;

/// Most redirects followed for one request.
const MAX_REDIRECTS: usize = 10;

/// Where a server is and how to reach it.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpConfig {
    /// The server's endpoint.
    pub url: String,
    /// Headers sent with every request (credentials); values are resolved by the host.
    pub headers: Vec<(String, String)>,
}

impl std::fmt::Debug for HttpConfig {
    /// Shows the names of the headers, never their values: they are credentials.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HttpConfig")
            .field("url", &self.url)
            .field(
                "headers",
                &self
                    .headers
                    .iter()
                    .map(|(name, _)| name)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

struct Inner {
    client: reqwest::Client,
    config: HttpConfig,
    session: Mutex<Option<String>>,
    /// The version the handshake settled on; until then the one offered.
    version: Mutex<&'static str>,
    next_id: AtomicU64,
    alive: AtomicBool,
    notify: mpsc::UnboundedSender<ServerNotification>,
}

/// A client that follows redirects only to where the server is: its headers are the person's
/// credentials for that server, and reqwest would take a header such as `x-api-key` along to any
/// other. Elsewhere the redirect is the answer, which then fails as one.
fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if attempt
                .previous()
                .first()
                .is_some_and(|first| first.origin() == attempt.url().origin())
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .expect("the HTTP client starts")
}

/// A server reached over HTTP.
pub struct HttpTransport {
    inner: Arc<Inner>,
    notifications: Mutex<Option<mpsc::UnboundedReceiver<ServerNotification>>>,
    listener: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl HttpTransport {
    /// A transport for the server at `config.url`; nothing is sent until the first request.
    pub fn new(config: HttpConfig) -> Self {
        let (notify, notifications) = mpsc::unbounded_channel();
        Self {
            inner: Arc::new(Inner {
                client: client(),
                config,
                session: Mutex::new(None),
                version: Mutex::new(PROTOCOL_VERSION),
                next_id: AtomicU64::new(1),
                alive: AtomicBool::new(true),
                notify,
            }),
            notifications: Mutex::new(Some(notifications)),
            listener: Mutex::new(None),
        }
    }
}

impl Inner {
    /// The protocol version in use: the one offered until the handshake or probe settled it.
    fn version(&self) -> &'static str {
        *self
            .version
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the stateless revision is in use: no sessions, per-request headers.
    fn is_modern(&self) -> bool {
        self.version() == PROTOCOL_VERSION
    }

    fn builder(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let version = self.version();
        let mut request = request.header("MCP-Protocol-Version", version);
        for (name, value) in &self.config.headers {
            request = request.header(name, value);
        }
        if let Some(session) = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            request = request.header(SESSION_HEADER, session);
        }
        request
    }

    /// The client stopped waiting for request `id`: tells the server, best effort, and reports the
    /// timeout.
    async fn gave_up_on(&self, id: u64) -> McpError {
        // Closing the response stream is the cancellation of the stateless revision.
        if self.is_modern() {
            return McpError::Timeout;
        }
        let _ = self
            .builder(self.client.post(&self.config.url))
            .header("Accept", "application/json, text/event-stream")
            .timeout(Duration::from_secs(2))
            .json(&jsonrpc::cancelled(id))
            .send()
            .await;
        McpError::Timeout
    }

    fn remember_session(&self, response: &reqwest::Response) {
        if let Some(session) = response
            .headers()
            .get(SESSION_HEADER)
            .and_then(|value| value.to_str().ok())
        {
            *self
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(session.to_owned());
        }
    }

    /// `response` when it succeeded; otherwise the JSON-RPC error in its body when it has one (a
    /// stateless server answers an unsupported version or a header mismatch with HTTP 400 and
    /// one), else an error naming the status.
    async fn check_status(
        &self,
        response: reqwest::Response,
    ) -> Result<reqwest::Response, McpError> {
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND
            && self
                .session
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_some()
        {
            // The server forgot the session: this connection is over.
            self.alive.store(false, Ordering::SeqCst);
            return Err(McpError::Closed);
        }
        if status.is_success() {
            return Ok(response);
        }
        let body = tokio::time::timeout(Duration::from_secs(5), response.bytes())
            .await
            .ok()
            .and_then(Result::ok)
            .filter(|bytes| bytes.len() <= MAX_ERROR_BODY_BYTES);
        let rpc = body
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|message| jsonrpc::error_of(&message));
        Err(rpc.unwrap_or_else(|| McpError::Protocol(format!("the server answered HTTP {status}"))))
    }

    /// Reads one message of a response body (JSON or an event) into `wanted`'s answer, passing
    /// notifications on.
    fn take_message(&self, message: &Value, wanted: u64) -> Option<Result<Value, McpError>> {
        match jsonrpc::classify(message)? {
            Incoming::Response(id, result) if id == wanted => Some(result),
            Incoming::Notification(method, params) => {
                let _ = self.notify.send(ServerNotification { method, params });
                None
            }
            // Progress arrives in the same stream as the answer; each chunk already restarts the
            // wait for the next one.
            Incoming::Progress(_) | Incoming::Response(..) | Incoming::ServerRequest(..) => None,
        }
    }
}

#[async_trait]
impl Transport for HttpTransport {
    fn set_protocol_version(&self, version: &'static str) {
        *self
            .inner
            .version
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = version;
    }

    async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, McpError> {
        self.request_with_headers(method, params, timeout, Vec::new())
            .await
    }

    fn mirrors_param_headers(&self) -> bool {
        self.inner.is_modern()
    }

    async fn request_with_headers(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        headers: Vec<(String, String)>,
    ) -> Result<Value, McpError> {
        let inner = &self.inner;
        if !self.is_alive() {
            return Err(McpError::Closed);
        }
        let id = inner.next_id.fetch_add(1, Ordering::SeqCst);
        let params = jsonrpc::with_progress_token(method, params, id);
        // `timeout` is how long the server may stay silent, not how long the call may take: every
        // event of the stream (progress, then the answer) starts the wait over.
        let mut request = inner
            .builder(inner.client.post(&inner.config.url))
            .header("Accept", "application/json, text/event-stream");
        if inner.is_modern() {
            request = request.header("Mcp-Method", method);
            if let Some(name) = crate::headers::name_of(method, &params) {
                request = request.header("Mcp-Name", crate::headers::encode_value(&name));
            }
            for (name, value) in &headers {
                request = request.header(name, value);
            }
        }
        let request = request.json(&jsonrpc::request(id, method, params));
        let Ok(sent) = tokio::time::timeout(timeout, request.send()).await else {
            return Err(inner.gave_up_on(id).await);
        };
        let mut response = inner.check_status(sent.map_err(map_error)?).await?;
        inner.remember_session(&response);
        let streamed = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|kind| kind.starts_with("text/event-stream"));
        if streamed {
            let mut parser = SseParser::default();
            // The wait starts over only for an event (progress or the answer); a keep-alive
            // comment is not a sign of work, as on stdio.
            let mut deadline = tokio::time::Instant::now() + timeout;
            loop {
                let Ok(chunk) = tokio::time::timeout_at(deadline, response.chunk()).await else {
                    return Err(inner.gave_up_on(id).await);
                };
                let Some(chunk) = chunk.map_err(map_error)? else {
                    break;
                };
                for data in parser.push(&String::from_utf8_lossy(&chunk)) {
                    deadline = tokio::time::Instant::now() + timeout;
                    let Ok(message) = serde_json::from_str::<Value>(&data) else {
                        continue;
                    };
                    if let Some(result) = inner.take_message(&message, id) {
                        return result;
                    }
                }
            }
            return Err(McpError::Protocol(
                "the event stream ended without an answer".to_owned(),
            ));
        }
        let Ok(body) = tokio::time::timeout(timeout, response.json::<Value>()).await else {
            return Err(inner.gave_up_on(id).await);
        };
        let messages = match body.map_err(map_error)? {
            Value::Array(messages) => messages,
            single => vec![single],
        };
        messages
            .iter()
            .find_map(|message| inner.take_message(message, id))
            .unwrap_or_else(|| Err(McpError::Protocol("the answer has no result".to_owned())))
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), McpError> {
        let inner = &self.inner;
        let response = inner
            .builder(inner.client.post(&inner.config.url))
            .header("Accept", "application/json, text/event-stream")
            .timeout(Duration::from_secs(15))
            .json(&jsonrpc::notification(method, params))
            .send()
            .await
            .map_err(map_error)?;
        inner.check_status(response).await?;
        if method == "notifications/initialized" {
            self.start_listener();
        }
        Ok(())
    }

    fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<ServerNotification>> {
        self.notifications
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    fn is_alive(&self) -> bool {
        self.inner.alive.load(Ordering::SeqCst)
    }

    async fn close(&self) {
        self.inner.alive.store(false, Ordering::SeqCst);
        if let Some(listener) = self
            .listener
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            listener.abort();
        }
        let session = self
            .inner
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if session.is_some() {
            // Best effort: tells the server the session is over.
            let _ = self
                .inner
                .builder(self.inner.client.delete(&self.inner.config.url))
                .timeout(Duration::from_secs(2))
                .send()
                .await;
        }
    }
}

impl HttpTransport {
    /// Opens the stream the server may use to send notifications on its own.
    fn start_listener(&self) {
        let inner = Arc::clone(&self.inner);
        let task = tokio::spawn(async move {
            for _ in 0..=MAX_LISTENER_RECONNECTS {
                if !inner.alive.load(Ordering::SeqCst) {
                    return;
                }
                let request = inner
                    .builder(inner.client.get(&inner.config.url))
                    .header("Accept", "text/event-stream");
                let Ok(mut response) = request.send().await else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                };
                // A server without a notification stream answers 405: nothing to listen to.
                if !response.status().is_success() {
                    return;
                }
                let mut parser = SseParser::default();
                while let Ok(Some(chunk)) = response.chunk().await {
                    for data in parser.push(&String::from_utf8_lossy(&chunk)) {
                        if let Ok(message) = serde_json::from_str::<Value>(&data)
                            && let Some(Incoming::Notification(method, params)) =
                                jsonrpc::classify(&message)
                        {
                            let _ = inner.notify.send(ServerNotification { method, params });
                        }
                    }
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        *self
            .listener
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(task);
    }
}

fn map_error(error: reqwest::Error) -> McpError {
    if error.is_timeout() {
        McpError::Timeout
    } else if error.is_connect() {
        McpError::Connect(error.without_url().to_string())
    } else {
        McpError::Protocol(error.without_url().to_string())
    }
}
