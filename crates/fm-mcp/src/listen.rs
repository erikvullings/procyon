//! The long-lived notification stream of protocol 2026-07-28 (task 0470): a `subscriptions/listen`
//! request that the server answers only when it ends the subscription. Its notifications arrive on
//! the transport's notification channel like any other.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::task::JoinHandle;

use crate::error::McpError;
use crate::transport::Transport;

/// How long the stream may stay silent: a day. The connection is re-opened after that.
const SILENCE: Duration = Duration::from_secs(24 * 60 * 60);
/// Failures in a row after which the subscription is given up; polling then keeps the list fresh.
const MAX_FAILURES: u32 = 3;

/// The notification types this client opts in to.
pub(crate) fn filter() -> Value {
    json!({"toolsListChanged": true})
}

/// Whether an acknowledgement (`notifications/subscriptions/acknowledged`) agreed to send tool
/// list changes.
pub(crate) fn acknowledges_tools(params: &Value) -> bool {
    params
        .pointer("/notifications/toolsListChanged")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Keeps one subscription open on `transport` until the connection ends. `params` are the
/// `subscriptions/listen` parameters, with the request metadata.
pub(crate) fn spawn(transport: Arc<dyn Transport>, params: Value) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut failures = 0;
        loop {
            let result = transport
                .request_with_headers("subscriptions/listen", params.clone(), SILENCE, Vec::new())
                .await;
            if !transport.is_alive() || matches!(result, Err(McpError::Closed)) {
                return;
            }
            match result {
                // The server ended the subscription gracefully: open it again.
                Ok(_) => failures = 0,
                Err(_) => {
                    failures += 1;
                    if failures >= MAX_FAILURES {
                        return;
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_acknowledgement_must_name_the_tool_list() {
        assert!(acknowledges_tools(
            &json!({"notifications": {"toolsListChanged": true}})
        ));
        assert!(!acknowledges_tools(
            &json!({"notifications": {"promptsListChanged": true}})
        ));
        assert!(!acknowledges_tools(&Value::Null));
    }
}
