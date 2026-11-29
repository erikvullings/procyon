//! JSON-RPC 2.0 messages as MCP uses them.

use serde_json::{Value, json};

use crate::error::McpError;

/// A request the client sends.
pub(crate) fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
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
    /// A notification from the server (`notifications/tools/list_changed`, ...).
    Notification(String),
    /// A request from the server, which this client cannot answer except `ping`.
    ServerRequest(Value, String),
}

pub(crate) fn classify(message: &Value) -> Option<Incoming> {
    let id = message.get("id").filter(|id| !id.is_null());
    let method = message.get("method").and_then(Value::as_str);
    match (id, method) {
        (Some(id), Some(method)) => Some(Incoming::ServerRequest(id.clone(), method.to_owned())),
        (None, Some(method)) => Some(Incoming::Notification(method.to_owned())),
        (Some(id), None) => {
            let id = id.as_u64()?;
            if let Some(error) = message.get("error") {
                return Some(Incoming::Response(
                    id,
                    Err(McpError::Rpc {
                        code: error.get("code").and_then(Value::as_i64).unwrap_or(-1),
                        message: error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("no message")
                            .to_owned(),
                    }),
                ));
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
                "notifications/tools/list_changed".to_owned()
            ))
        );
        assert_eq!(
            classify(&json!({"id": "x", "method": "ping"})),
            Some(Incoming::ServerRequest(json!("x"), "ping".to_owned()))
        );
        assert_eq!(classify(&json!({"nothing": true})), None);
    }
}
