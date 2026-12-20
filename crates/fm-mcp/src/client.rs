//! One connection to an MCP server: the handshake, the tool list and tool calls.

use std::sync::Arc;
use std::time::Duration;

use fm_agent::SourceTool;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::content::result_text;
use crate::error::McpError;
use crate::transport::Transport;
use crate::{PROTOCOL_VERSION, negotiate};

/// Most tools taken from one server; a longer list is cut.
const MAX_TOOLS: usize = 256;
/// Most pages of the tool list followed.
const MAX_PAGES: usize = 16;
/// Longest tool description passed on, in bytes: it goes into the model's prompt.
const MAX_DESCRIPTION_BYTES: usize = 2000;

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

/// A connected, initialised server.
pub struct McpClient {
    transport: Arc<dyn Transport>,
    options: ClientOptions,
}

impl McpClient {
    /// Performs the handshake over `transport`.
    ///
    /// # Errors
    ///
    /// [`McpError`] when the server does not answer, or speaks another protocol version.
    pub async fn connect(
        transport: Arc<dyn Transport>,
        options: ClientOptions,
    ) -> Result<Self, McpError> {
        let result = transport
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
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
        Ok(Self { transport, options })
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
                .transport
                .request("tools/list", params, self.options.request_timeout)
                .await?;
            let listed = page
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| McpError::Protocol("tools/list has no tools".to_owned()))?;
            tools.extend(listed.iter().filter_map(tool_def));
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
        let result = self
            .transport
            .request(
                "tools/call",
                json!({"name": name, "arguments": arguments}),
                self.options.call_timeout,
            )
            .await?;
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
