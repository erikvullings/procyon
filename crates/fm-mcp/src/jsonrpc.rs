//! JSON-RPC 2.0 messages as MCP uses them.

use serde_json::{Value, json};

use crate::error::McpError;

/// A request the client sends.
pub(crate) fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

/// Adds the progress token to a `tools/call`, so the server can report progress for it. The token
/// is the request id, which is how a progress notification finds its request again.
pub(crate) fn with_progress_token(method: &str, params: Value, id: u64) -> Value {
    let mut params = params;
    if method == "tools/call"
        && let Some(object) = params.as_object_mut()
    {
        // The per-request metadata of protocol 2026-07-28 may be there already.
        let meta = object.entry("_meta").or_insert_with(|| json!({}));
        if let Some(meta) = meta.as_object_mut() {
            meta.insert("progressToken".to_owned(), json!(id));
        }
    }
    params
}

/// Tells the server that the client stopped waiting for request `id`.
pub(crate) fn cancelled(id: u64) -> Value {
    notification(
        "notifications/cancelled",
        json!({"requestId": id, "reason": "the client stopped waiting"}),
    )
}

/// A notification (no id, no answer).
pub(crate) fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

/// What one incoming message is.
#[derive(Debug, PartialEq)]
pub(crate) enum Incoming {
    /// The answer to request `id`: the result, or the server's error.
    Response(u64, Result<Value, McpError>),
    /// Progress of the request whose progress token is this (`notifications/progress`): the server
    /// is still working, so the request's timeout starts over.
    Progress(u64),
    /// A notification from the server (`notifications/tools/list_changed`, ...).
    Notification(String, Value),
    /// A request from the server, which this client cannot answer except `ping`.
    ServerRequest(Value, String),
}

/// The error a JSON-RPC message carries, when it carries one.
pub(crate) fn error_of(message: &Value) -> Option<McpError> {
    let error = message.get("error")?;
    Some(McpError::Rpc {
        code: error.get("code").and_then(Value::as_i64).unwrap_or(-1),
        message: error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("no message")
            .to_owned(),
        data: error.get("data").cloned(),
    })
}

pub(crate) fn classify(message: &Value) -> Option<Incoming> {
    let id = message.get("id").filter(|id| !id.is_null());
    let method = message.get("method").and_then(Value::as_str);
    match (id, method) {
        (Some(id), Some(method)) => Some(Incoming::ServerRequest(id.clone(), method.to_owned())),
        (None, Some("notifications/progress")) => message
            .pointer("/params/progressToken")
            .and_then(Value::as_u64)
            .map(Incoming::Progress),
        (None, Some(method)) => Some(Incoming::Notification(
            method.to_owned(),
            message.get("params").cloned().unwrap_or(Value::Null),
        )),
        (Some(id), None) => {
            let id = id.as_u64()?;
            if let Some(error) = error_of(message) {
                return Some(Incoming::Response(id, Err(error)));
            }
            Some(Incoming::Response(
                id,
                Ok(message.get("result").cloned().unwrap_or(Value::Null)),
            ))
        }
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_told_apart() {
        assert_eq!(
            classify(&json!({"jsonrpc": "2.0", "id": 3, "result": {"a": 1}})),
            Some(Incoming::Response(3, Ok(json!({"a": 1}))))
        );
        assert!(matches!(
            classify(&json!({"id": 4, "error": {"code": -32000, "message": "bad"}})),
            Some(Incoming::Response(
                4,
                Err(McpError::Rpc { code: -32000, .. })
            ))
        ));
        assert_eq!(
            classify(&json!({"method": "notifications/tools/list_changed"})),
            Some(Incoming::Notification(
                "notifications/tools/list_changed".to_owned(),
                Value::Null
            ))
        );
        assert_eq!(
            classify(&json!({"id": "x", "method": "ping"})),
            Some(Incoming::ServerRequest(json!("x"), "ping".to_owned()))
        );
        assert_eq!(classify(&json!({"nothing": true})), None);
        assert_eq!(
            classify(
                &json!({"method": "notifications/progress", "params": {"progressToken": 7, "progress": 1}})
            ),
            Some(Incoming::Progress(7))
        );
    }

    #[test]
    fn only_a_tool_call_gets_a_progress_token() {
        let call = with_progress_token("tools/call", json!({"name": "x"}), 5);
        assert_eq!(call["_meta"]["progressToken"], 5);
        assert_eq!(with_progress_token("tools/list", json!({}), 5), json!({}));
        let kept = with_progress_token(
            "tools/call",
            json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}}),
            6,
        );
        assert_eq!(kept["_meta"]["progressToken"], 6);
        assert_eq!(
            kept["_meta"]["io.modelcontextprotocol/protocolVersion"],
            "2026-07-28"
        );
        assert_eq!(cancelled(5)["params"]["requestId"], 5);
    }
}
