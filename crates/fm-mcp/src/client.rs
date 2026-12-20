//! One connection to an MCP server: the handshake, the tool list and tool calls.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fm_agent::SourceTool;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::content::result_text;
use crate::error::McpError;
use crate::headers::{ParamHeader, param_header_values, param_headers};
use crate::transport::Transport;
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
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(60),
            call_timeout: Duration::from_secs(60),
        }
    }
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

/// How the connection works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Era {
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
fn with_meta(params: Value) -> Value {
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
                json!({}),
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
async fn probe(transport: &dyn Transport, options: ClientOptions) -> Probe {
    let timeout = options.request_timeout.min(PROBE_TIMEOUT);
    match transport
        .request_with_headers("server/discover", with_meta(json!({})), timeout, Vec::new())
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
        match probe(&*transport, options).await {
            Probe::Stateless { ttl_ms } => {
                transport.set_protocol_version(PROTOCOL_VERSION);
                Ok(Self::new(transport, options, Era::Stateless, ttl_ms))
            }
            Probe::Handshake => Self::handshake(transport, options).await,
            Probe::Refused(error) => {
                transport.close().await;
                Err(error)
            }
        }
    }

    fn new(transport: Arc<dyn Transport>, options: ClientOptions, era: Era, ttl_ms: u64) -> Self {
        Self {
            transport,
            options,
            era,
            ttl_ms: AtomicU64::new(ttl_ms),
            param_headers: Mutex::new(HashMap::new()),
        }
    }

    async fn handshake(
        transport: Arc<dyn Transport>,
        options: ClientOptions,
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
        Ok(Self::new(transport, options, Era::Handshake, 0))
    }

    /// Whether the connection is stateless (2026-07-28): list changes are not pushed, so the
    /// tool list is asked again when it goes stale.
    pub fn is_stateless(&self) -> bool {
        self.era == Era::Stateless
    }

    /// How often to ask for the tool list again on a stateless connection: when the server said it
    /// goes stale, but not oftener than every 30 seconds nor rarer than every 5 minutes.
    pub fn refresh_interval(&self) -> Option<Duration> {
        self.is_stateless().then(|| {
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
            with_meta(params)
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
        let result = self
            .rpc(
                "tools/call",
                json!({"name": name, "arguments": arguments}),
                self.options.call_timeout,
                headers,
            )
            .await?;
        // A server that needs the person (sampling, elicitation) answers with a request for
        // input; this client offers none of those, so it cannot go on.
        if result.get("resultType").and_then(Value::as_str) == Some("input_required") {
            return Err(McpError::Tool(
                "the tool needs more input from the client (sampling or elicitation), which \
                 Procyon does not offer"
                    .to_owned(),
            ));
        }
        let (text, failed) = result_text(&result);
        if failed {
            Err(McpError::Tool(text))
        } else {
            Ok(ToolCallOutcome { text })
        }
    }

    /// The methods of the server's notifications, once.
    pub fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<String>> {
        self.transport.take_notifications()
    }

    /// Whether the connection is up.
    pub fn is_alive(&self) -> bool {
        self.transport.is_alive()
    }

    /// Ends the connection.
    pub async fn close(&self) {
        self.transport.close().await;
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
        description: fm_agent::truncate_to_bytes(description, MAX_DESCRIPTION_BYTES).to_owned(),
        schema,
        read_only: tool
            .pointer("/annotations/readOnlyHint")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}
