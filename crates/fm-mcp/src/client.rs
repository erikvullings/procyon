//! One connection to an MCP server: the handshake, the tool list and tool calls.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sendril_agent::SourceTool;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::content::result_text;
use crate::error::McpError;
use crate::headers::{ParamHeader, param_header_values, param_headers};
use crate::input::{self, InputHandler, MAX_ROUNDS, capabilities_json};
use crate::tasks::{CancelOnDrop, failure, poll_interval, task_params};
use crate::transport::{ServerNotification, Transport};
use crate::version::{Offer, judge, nothing_in_common};
use crate::{LEGACY_VERSIONS, PROTOCOL_VERSION, negotiate};

/// Most tools taken from one server; a longer list is cut.
const MAX_TOOLS: usize = 256;
/// Most pages of the tool list followed.
const MAX_PAGES: usize = 16;
/// Longest tool description passed on, in bytes: it goes into the model's prompt.
const MAX_DESCRIPTION_BYTES: usize = 2000;

/// How long the `server/discover` probe waits before the server counts as one with a handshake.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// The error code of `UnsupportedProtocolVersionError`.
const UNSUPPORTED_VERSION_CODE: i64 = -32022;

/// How long the client waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientOptions {
    /// For the handshake and the tool list.
    pub request_timeout: Duration,
    /// For one tool call.
    pub call_timeout: Duration,
    /// How long a call may take in all when the server turns it into a task (the tasks
    /// extension); each poll is still bounded by `request_timeout`.
    pub task_timeout: Duration,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(60),
            call_timeout: Duration::from_secs(60),
            task_timeout: Duration::from_secs(30 * 60),
        }
    }
}

/// What a connection should do beyond the basics.
#[derive(Clone)]
pub struct Setup {
    /// The era an earlier connection to the same server found out: the probe is skipped.
    pub era: Option<Era>,
    /// How the host answers a server's requests for input; `None` declines them all.
    pub input: Option<Arc<dyn InputHandler>>,
    /// Whether to declare the tasks extension (a stateless connection only).
    pub tasks: bool,
    /// Whether to open a `subscriptions/listen` stream for list changes (a stateless connection
    /// only; without it the tool list is asked for again when it goes stale).
    pub listen: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            era: None,
            input: None,
            tasks: true,
            listen: false,
        }
    }
}

/// Whether a server's cached answer may be shared between users (`cacheScope`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheScope {
    /// No user-specific data: any client or intermediary may reuse it.
    Public,
    /// User-specific: only this connection may reuse it.
    Private,
}

/// A tool as the server lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDef {
    /// The tool's name.
    pub name: String,
    /// What it does.
    pub description: String,
    /// JSON Schema of its arguments.
    pub schema: Value,
    /// The tool's `readOnlyHint` annotation.
    pub read_only: bool,
}

impl From<ToolDef> for SourceTool {
    fn from(tool: ToolDef) -> Self {
        Self {
            name: tool.name,
            description: tool.description,
            schema: tool.schema,
            read_only_hint: tool.read_only,
        }
    }
}

/// What a tool call returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCallOutcome {
    /// The result as text.
    pub text: String,
}

/// How a connection to a server works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Era {
    /// A handshake settled the version; the server keeps the connection's state.
    Handshake,
    /// Stateless (2026-07-28): every request carries its version and capabilities.
    Stateless,
}

/// A connected server.
pub struct McpClient {
    transport: Arc<dyn Transport>,
    options: ClientOptions,
    era: Era,
    /// How long the server said its last tool list stays fresh, in milliseconds (stateless only).
    ttl_ms: AtomicU64,
    /// The arguments each tool wants mirrored into HTTP headers.
    param_headers: Mutex<HashMap<String, Vec<ParamHeader>>>,
    /// The `cacheScope` of the last tool list.
    scope: Mutex<Option<CacheScope>>,
    /// How the host answers requests for input.
    input: Option<Arc<dyn InputHandler>>,
    /// The capabilities declared in every stateless request.
    capabilities: Value,
    /// Whether the server agreed to push tool list changes on the subscription.
    pushed: AtomicBool,
    /// The task keeping the `subscriptions/listen` stream open.
    listener: Mutex<Option<JoinHandle<()>>>,
}

/// What the `server/discover` probe found out.
enum Probe {
    /// A stateless server.
    Stateless { ttl_ms: u64 },
    /// A server with a handshake, or one that does not know `server/discover`.
    Handshake,
    /// The connection cannot be used; why.
    Refused(McpError),
}

/// Adds the per-request metadata of the stateless revision to `params`.
fn with_meta(params: Value, capabilities: &Value) -> Value {
    let mut params = if params.is_object() {
        params
    } else {
        json!({})
    };
    if let Some(object) = params.as_object_mut() {
        let meta = object.entry("_meta").or_insert_with(|| json!({}));
        if let Some(meta) = meta.as_object_mut() {
            meta.insert(
                "io.modelcontextprotocol/protocolVersion".to_owned(),
                json!(PROTOCOL_VERSION),
            );
            meta.insert(
                "io.modelcontextprotocol/clientInfo".to_owned(),
                json!({"name": "procyon", "version": env!("CARGO_PKG_VERSION")}),
            );
            meta.insert(
                "io.modelcontextprotocol/clientCapabilities".to_owned(),
                capabilities.clone(),
            );
        }
    }
    params
}

fn versions_of(value: &Value) -> Option<Vec<String>> {
    Some(
        value
            .as_array()?
            .iter()
            .filter_map(|version| version.as_str().map(str::to_owned))
            .collect(),
    )
}

/// Asks `server/discover` and decides which way this server is spoken to.
async fn probe(transport: &dyn Transport, options: ClientOptions, capabilities: &Value) -> Probe {
    let timeout = options.request_timeout.min(PROBE_TIMEOUT);
    match transport
        .request_with_headers(
            "server/discover",
            with_meta(json!({}), capabilities),
            timeout,
            Vec::new(),
        )
        .await
    {
        Ok(result) => match result.get("supportedVersions").and_then(versions_of) {
            Some(supported) => match judge(&supported) {
                Offer::Modern => Probe::Stateless {
                    ttl_ms: result.get("ttlMs").and_then(Value::as_u64).unwrap_or(0),
                },
                Offer::Legacy => Probe::Handshake,
                Offer::None(theirs) => Probe::Refused(nothing_in_common(&theirs)),
            },
            // An answer that is no discover result: a server with a handshake that took the probe
            // for something else.
            None => Probe::Handshake,
        },
        Err(McpError::Rpc {
            code: UNSUPPORTED_VERSION_CODE,
            data,
            ..
        }) => {
            let theirs = data
                .as_ref()
                .and_then(|data| data.get("supported"))
                .and_then(versions_of)
                .unwrap_or_default();
            match judge(&theirs) {
                Offer::Legacy => Probe::Handshake,
                Offer::Modern | Offer::None(_) => Probe::Refused(nothing_in_common(&theirs)),
            }
        }
        // The server is gone or cannot be reached: a handshake would not help.
        Err(error @ (McpError::Closed | McpError::Connect(_))) => Probe::Refused(error),
        // Any other answer, or none, is how a server with a handshake meets an unknown request.
        Err(_) => Probe::Handshake,
    }
}

impl McpClient {
    /// Connects over `transport`: probes with `server/discover` and goes on statelessly when the
    /// server answers it, else performs the `initialize` handshake.
    ///
    /// # Errors
    ///
    /// [`McpError`] when the server does not answer, or speaks no protocol version in common.
    pub async fn connect(
        transport: Arc<dyn Transport>,
        options: ClientOptions,
    ) -> Result<Self, McpError> {
        Self::connect_with(transport, options, Setup::default()).await
    }

    /// [`connect`](Self::connect) with a [`Setup`]: a remembered era skips the probe, so a server
    /// that never answers an unknown request costs its wait once, not on every reconnect.
    ///
    /// # Errors
    ///
    /// [`McpError`] when the server does not answer, or speaks no protocol version in common.
    pub async fn connect_with(
        transport: Arc<dyn Transport>,
        options: ClientOptions,
        setup: Setup,
    ) -> Result<Self, McpError> {
        let capabilities = capabilities_json(setup.input.as_ref(), setup.tasks);
        let era = match setup.era {
            Some(era) => era,
            None => match probe(&*transport, options, &capabilities).await {
                Probe::Stateless { ttl_ms } => {
                    return Ok(Self::stateless(
                        transport,
                        options,
                        setup,
                        capabilities,
                        ttl_ms,
                    ));
                }
                Probe::Handshake => Era::Handshake,
                Probe::Refused(error) => {
                    transport.close().await;
                    return Err(error);
                }
            },
        };
        match era {
            Era::Stateless => Ok(Self::stateless(transport, options, setup, capabilities, 0)),
            Era::Handshake => Self::handshake(transport, options, setup).await,
        }
    }

    fn stateless(
        transport: Arc<dyn Transport>,
        options: ClientOptions,
        setup: Setup,
        capabilities: Value,
        ttl_ms: u64,
    ) -> Self {
        transport.set_protocol_version(PROTOCOL_VERSION);
        let client = Self::new(
            transport,
            options,
            Era::Stateless,
            ttl_ms,
            setup.input,
            capabilities,
        );
        if setup.listen {
            let params = with_meta(
                json!({"notifications": crate::listen::filter()}),
                &client.capabilities,
            );
            *client
                .listener
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(crate::listen::spawn(Arc::clone(&client.transport), params));
        }
        client
    }

    fn new(
        transport: Arc<dyn Transport>,
        options: ClientOptions,
        era: Era,
        ttl_ms: u64,
        input: Option<Arc<dyn InputHandler>>,
        capabilities: Value,
    ) -> Self {
        Self {
            transport,
            options,
            era,
            ttl_ms: AtomicU64::new(ttl_ms),
            param_headers: Mutex::new(HashMap::new()),
            scope: Mutex::new(None),
            input,
            capabilities,
            pushed: AtomicBool::new(false),
            listener: Mutex::new(None),
        }
    }

    /// How this connection works; remember it and pass it to [`connect_with`](Self::connect_with)
    /// next time to skip the probe.
    pub fn era(&self) -> Era {
        self.era
    }

    /// Whether the server cached tool list may be shared (`cacheScope` of the last list); `None`
    /// before a list was read or on a connection with a handshake. Caches here are per connection,
    /// so nothing is shared either way.
    pub fn tools_cache_scope(&self) -> Option<CacheScope> {
        *self
            .scope
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes a notification of the server that concerns the connection itself: the
    /// acknowledgement of the `subscriptions/listen` stream.
    pub fn observe(&self, notification: &ServerNotification) {
        if notification.method == "notifications/subscriptions/acknowledged" {
            self.pushed.store(
                crate::listen::acknowledges_tools(&notification.params),
                Ordering::Relaxed,
            );
        }
    }

    async fn handshake(
        transport: Arc<dyn Transport>,
        options: ClientOptions,
        setup: Setup,
    ) -> Result<Self, McpError> {
        let result = transport
            .request(
                "initialize",
                json!({
                    "protocolVersion": LEGACY_VERSIONS[0],
                    "capabilities": {},
                    "clientInfo": {"name": "procyon", "version": env!("CARGO_PKG_VERSION")}
                }),
                options.request_timeout,
            )
            .await?;
        let version = result
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("none");
        let version = match negotiate(version) {
            Ok(version) => version,
            Err(error) => {
                transport.close().await;
                return Err(error);
            }
        };
        transport.set_protocol_version(version);
        transport
            .notify("notifications/initialized", json!({}))
            .await?;
        Ok(Self::new(
            transport,
            options,
            Era::Handshake,
            0,
            setup.input,
            json!({}),
        ))
    }

    /// Whether the connection is stateless (2026-07-28): list changes are not pushed, so the
    /// tool list is asked again when it goes stale.
    pub fn is_stateless(&self) -> bool {
        self.era == Era::Stateless
    }

    /// How often to ask for the tool list again on a stateless connection: when the server said it
    /// goes stale, but not oftener than every 30 seconds nor rarer than every 5 minutes. When the
    /// server agreed to push list changes the list is only checked at the longest interval.
    pub fn refresh_interval(&self) -> Option<Duration> {
        self.is_stateless().then(|| {
            if self.pushed.load(Ordering::Relaxed) {
                return Duration::from_secs(300);
            }
            Duration::from_millis(self.ttl_ms.load(Ordering::Relaxed))
                .clamp(Duration::from_secs(30), Duration::from_secs(300))
        })
    }

    /// One request, with the metadata of the connection's era.
    async fn rpc(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        headers: Vec<(String, String)>,
    ) -> Result<Value, McpError> {
        let params = if self.is_stateless() {
            with_meta(params, &self.capabilities)
        } else {
            params
        };
        self.transport
            .request_with_headers(method, params, timeout, headers)
            .await
    }

    /// The server's tools, following the pages it offers.
    ///
    /// # Errors
    ///
    /// [`McpError`] when the server cannot be asked or answers something that is not a list.
    pub async fn list_tools(&self) -> Result<Vec<ToolDef>, McpError> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let params = cursor
                .as_ref()
                .map_or_else(|| json!({}), |cursor| json!({"cursor": cursor}));
            let page = self
                .rpc(
                    "tools/list",
                    params,
                    self.options.request_timeout,
                    Vec::new(),
                )
                .await?;
            if let Some(ttl) = page.get("ttlMs").and_then(Value::as_u64) {
                self.ttl_ms.store(ttl, Ordering::Relaxed);
            }
            let scope = match page.get("cacheScope").and_then(Value::as_str) {
                Some("public") => Some(CacheScope::Public),
                Some("private") => Some(CacheScope::Private),
                _ => None,
            };
            if scope.is_some() {
                *self
                    .scope
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = scope;
            }
            let listed = page
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| McpError::Protocol("tools/list has no tools".to_owned()))?;
            for tool in listed.iter().filter_map(tool_def) {
                if self.transport.mirrors_param_headers() {
                    match param_headers(&tool.schema) {
                        Ok(headers) => {
                            self.param_headers
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .insert(tool.name.clone(), headers);
                        }
                        Err(reason) => {
                            tracing::warn!(tool = %tool.name, %reason, "left out an MCP tool with a bad x-mcp-header");
                            continue;
                        }
                    }
                }
                tools.push(tool);
            }
            cursor = page
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if cursor.is_none() || tools.len() >= MAX_TOOLS {
                break;
            }
        }
        tools.truncate(MAX_TOOLS);
        Ok(tools)
    }

    /// Calls a tool.
    ///
    /// # Errors
    ///
    /// [`McpError::Tool`] when the tool reports failure, other [`McpError`]s when it could not be
    /// called.
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<ToolCallOutcome, McpError> {
        let headers = self
            .param_headers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(name)
            .map(|headers| param_header_values(headers, &arguments))
            .unwrap_or_default();
        // A server that needs more first answers with `input_required`; the call is repeated as a
        // new request with what the host answered and the state the server handed back.
        let mut retry: Option<(Value, Option<String>)> = None;
        for _ in 0..MAX_ROUNDS {
            let mut params = json!({"name": name, "arguments": arguments});
            if let (Some(object), Some((responses, state))) = (params.as_object_mut(), &retry) {
                if responses.as_object().is_some_and(|map| !map.is_empty()) {
                    object.insert("inputResponses".to_owned(), responses.clone());
                }
                if let Some(state) = state {
                    object.insert("requestState".to_owned(), json!(state));
                }
            }
            let result = self
                .rpc(
                    "tools/call",
                    params,
                    self.options.call_timeout,
                    headers.clone(),
                )
                .await?;
            match result.get("resultType").and_then(Value::as_str) {
                Some("input_required") => {
                    let requests = result.get("inputRequests").cloned().unwrap_or(Value::Null);
                    let responses = input::answer(self.input.as_ref(), &requests).await?;
                    let state = result
                        .get("requestState")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    retry = Some((responses, state));
                }
                Some("task") => return self.finish_task(&result).await,
                _ => return outcome_of(&result),
            }
        }
        Err(McpError::Tool(
            "the tool kept asking for input and never answered".to_owned(),
        ))
    }

    /// Follows a task the server started for a call until it ends (the tasks extension).
    async fn finish_task(&self, created: &Value) -> Result<ToolCallOutcome, McpError> {
        let Some(task_id) = created.get("taskId").and_then(Value::as_str) else {
            return Err(McpError::Protocol("the task has no taskId".to_owned()));
        };
        let mut guard = CancelOnDrop::new(
            Arc::clone(&self.transport),
            with_meta(task_params(task_id), &self.capabilities),
        );
        let deadline = tokio::time::Instant::now() + self.options.task_timeout;
        let mut wait = poll_interval(created);
        loop {
            tokio::time::sleep(wait).await;
            if tokio::time::Instant::now() >= deadline {
                // The guard cancels the task as it goes out of scope.
                return Err(McpError::Timeout);
            }
            let task = self
                .rpc(
                    "tasks/get",
                    task_params(task_id),
                    self.options.request_timeout,
                    Vec::new(),
                )
                .await?;
            wait = poll_interval(&task);
            match task.get("status").and_then(Value::as_str) {
                Some("completed") => {
                    guard.disarm();
                    return outcome_of(task.get("result").unwrap_or(&Value::Null));
                }
                Some("failed") => {
                    guard.disarm();
                    return Err(failure(&task));
                }
                Some("cancelled") => {
                    guard.disarm();
                    let note = task
                        .get("statusMessage")
                        .and_then(Value::as_str)
                        .unwrap_or("no reason given");
                    return Err(McpError::Tool(format!("the task was cancelled: {note}")));
                }
                Some("input_required") => {
                    let requests = task.get("inputRequests").cloned().unwrap_or(Value::Null);
                    let responses = input::answer(self.input.as_ref(), &requests).await?;
                    self.rpc(
                        "tasks/update",
                        json!({"taskId": task_id, "inputResponses": responses}),
                        self.options.request_timeout,
                        Vec::new(),
                    )
                    .await?;
                    // The task moves on as soon as it has its answers: look again soon.
                    wait = Duration::from_millis(100);
                }
                // "working", or a status this client does not know: keep waiting.
                _ => {}
            }
        }
    }

    /// The methods of the server's notifications, once.
    pub fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<ServerNotification>> {
        self.transport.take_notifications()
    }

    /// Whether the connection is up.
    pub fn is_alive(&self) -> bool {
        self.transport.is_alive()
    }

    /// Ends the connection.
    pub async fn close(&self) {
        if let Some(listener) = self
            .listener
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            listener.abort();
        }
        self.transport.close().await;
    }
}

/// What a finished call returned: its text, or the tool's own error.
fn outcome_of(result: &Value) -> Result<ToolCallOutcome, McpError> {
    let (text, failed) = result_text(result);
    if failed {
        Err(McpError::Tool(text))
    } else {
        Ok(ToolCallOutcome { text })
    }
}

fn tool_def(tool: &Value) -> Option<ToolDef> {
    // A tool without a name cannot be called, and its name would be a bare `source__`.
    let name = tool
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())?
        .to_owned();
    let description = tool
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let schema = tool
        .get("inputSchema")
        .filter(|schema| schema.is_object())
        .cloned()
        .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
    Some(ToolDef {
        name,
        description: sendril_agent::text::truncate_to_bytes(description, MAX_DESCRIPTION_BYTES)
            .to_owned(),
        schema,
        read_only: tool
            .pointer("/annotations/readOnlyHint")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}
