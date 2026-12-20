use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::error::McpError;

/// A notification the server sent on its own: its method and its parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerNotification {
    /// The method (`notifications/tools/list_changed`).
    pub method: String,
    /// The parameters; `null` when it has none.
    pub params: Value,
}

impl ServerNotification {
    /// A notification without parameters.
    pub fn new(method: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            params: Value::Null,
        }
    }
}

/// How messages reach a server and its answers come back.
#[async_trait]
pub trait Transport: Send + Sync {
    /// Sends a request and waits for its result.
    async fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, McpError>;
    /// Like [`request`](Self::request), with HTTP headers the caller derived from the request
    /// (`Mcp-Param-*`); transports without headers ignore them.
    async fn request_with_headers(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        _headers: Vec<(String, String)>,
    ) -> Result<Value, McpError> {
        self.request(method, params, timeout).await
    }
    /// Whether the transport mirrors `x-mcp-header` arguments into headers, so a tool that
    /// annotates them wrongly must be left out.
    fn mirrors_param_headers(&self) -> bool {
        false
    }
    /// Sends a notification.
    async fn notify(&self, method: &str, params: Value) -> Result<(), McpError>;
    /// The notifications the server sends (`notifications/tools/list_changed`), once; `None`
    /// after the first call.
    fn take_notifications(&self) -> Option<mpsc::UnboundedReceiver<ServerNotification>>;
    /// Whether the connection is still up.
    fn is_alive(&self) -> bool;
    /// Tells the transport which protocol version the handshake settled on, for transports that
    /// name it in every message (the HTTP header).
    fn set_protocol_version(&self, _version: &'static str) {}
    /// Ends the connection; a child process is killed.
    async fn close(&self);
}
