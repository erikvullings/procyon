//! The tasks extension (`io.modelcontextprotocol/tasks`, task 0470): a server may answer a
//! `tools/call` with a task handle instead of the result. The client polls `tasks/get` until the
//! task is `completed`, `failed` or `cancelled`, answers input requests of an `input_required`
//! task with `tasks/update`, and cancels the task with `tasks/cancel` when the caller gives up.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::error::McpError;
use crate::transport::Transport;

/// Shortest and longest wait between two polls, whatever the server suggests.
const MIN_POLL: Duration = Duration::from_millis(100);
const MAX_POLL: Duration = Duration::from_secs(5);
/// The wait before the first poll, and when the server suggests none.
const DEFAULT_POLL: Duration = Duration::from_secs(1);

/// The wait the task asks for before it is asked again.
pub(crate) fn poll_interval(task: &Value) -> Duration {
    task.get("pollIntervalMs")
        .and_then(Value::as_u64)
        .map_or(DEFAULT_POLL, Duration::from_millis)
        .clamp(MIN_POLL, MAX_POLL)
}

/// The error a failed task carries, as an [`McpError`].
pub(crate) fn failure(task: &Value) -> McpError {
    let error = task.get("error");
    McpError::Rpc {
        code: error
            .and_then(|error| error.get("code"))
            .and_then(Value::as_i64)
            .unwrap_or(-1),
        message: error
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .or_else(|| task.get("statusMessage").and_then(Value::as_str))
            .unwrap_or("the task failed")
            .to_owned(),
        data: error.and_then(|error| error.get("data")).cloned(),
    }
}

/// Cancels a task when dropped while armed: the caller stopped waiting (the turn was stopped), so
/// the work the server started should stop too. Best effort, in the background.
pub(crate) struct CancelOnDrop {
    transport: Arc<dyn Transport>,
    /// The `tasks/cancel` parameters, with the request metadata.
    params: Value,
    armed: bool,
}

impl CancelOnDrop {
    pub(crate) fn new(transport: Arc<dyn Transport>, params: Value) -> Self {
        Self {
            transport,
            params,
            armed: true,
        }
    }

    /// The task ended by itself: nothing to cancel.
    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let transport = Arc::clone(&self.transport);
        let params = self.params.clone();
        runtime.spawn(async move {
            let _ = transport
                .request_with_headers("tasks/cancel", params, Duration::from_secs(5), Vec::new())
                .await;
        });
    }
}

/// The parameters of `tasks/get` and `tasks/cancel`.
pub(crate) fn task_params(task_id: &str) -> Value {
    json!({"taskId": task_id})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_poll_interval_follows_the_server_within_bounds() {
        assert_eq!(poll_interval(&json!({})), DEFAULT_POLL);
        assert_eq!(poll_interval(&json!({"pollIntervalMs": 5})), MIN_POLL);
        assert_eq!(
            poll_interval(&json!({"pollIntervalMs": 2500})),
            Duration::from_millis(2500)
        );
        assert_eq!(
            poll_interval(&json!({"pollIntervalMs": 3_600_000})),
            MAX_POLL
        );
    }

    #[test]
    fn a_failed_task_becomes_its_json_rpc_error() {
        let error = failure(
            &json!({"status": "failed", "error": {"code": -32000, "message": "boom", "data": {"a": 1}}}),
        );
        assert_eq!(
            error,
            McpError::Rpc {
                code: -32000,
                message: "boom".into(),
                data: Some(json!({"a": 1}))
            }
        );
        let bare = failure(&json!({"status": "failed", "statusMessage": "disk full"}));
        assert!(matches!(bare, McpError::Rpc { message, .. } if message == "disk full"));
    }
}
