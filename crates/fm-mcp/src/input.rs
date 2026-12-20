//! Server requests for input (task 0470): since protocol 2026-07-28 a server does not send its own
//! requests. It answers a `tools/call` with an `input_required` result whose `inputRequests` map
//! holds `elicitation/create`, `sampling/createMessage` or `roots/list` requests; the client
//! answers them and retries the call with `inputResponses` (the multi round-trip pattern).
//! The host decides how a request is answered by implementing [`InputHandler`]; without one the
//! client declares no such capability and a server that asks anyway gets a clear error.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Map, Value, json};

use crate::error::McpError;

/// Most rounds of one call: the server asks, the client answers and retries.
pub(crate) const MAX_ROUNDS: usize = 8;

/// What a host can answer; declared to the server in the client capabilities.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputCapabilities {
    /// `elicitation/create`: ask the person for a form or send them to a URL.
    pub elicitation: bool,
    /// `sampling/createMessage`: run a prompt on the person's model (deprecated in 2026-07-28).
    pub sampling: bool,
    /// `roots/list`: name the folders the server may work in (deprecated in 2026-07-28).
    pub roots: bool,
}

impl InputCapabilities {
    fn allows(self, method: &str) -> bool {
        match method {
            "elicitation/create" => self.elicitation,
            "sampling/createMessage" => self.sampling,
            "roots/list" => self.roots,
            _ => false,
        }
    }
}

/// How a host answers a server's requests for input.
#[async_trait]
pub trait InputHandler: Send + Sync {
    /// What this handler can answer.
    fn capabilities(&self) -> InputCapabilities;

    /// Answers one request: `method` is `elicitation/create`, `sampling/createMessage` or
    /// `roots/list`, `params` its parameters. The answer is the request's result (an
    /// `ElicitResult` with `action` and `content`, a `CreateMessageResult`, a `ListRootsResult`).
    /// `None` declines, which ends the call with an error.
    async fn handle(&self, method: &str, params: &Value) -> Option<Value>;
}

/// The client capabilities for the `_meta` of a stateless request.
pub(crate) fn capabilities_json(input: Option<&Arc<dyn InputHandler>>, tasks: bool) -> Value {
    let mut capabilities = Map::new();
    if let Some(handler) = input {
        let offered = handler.capabilities();
        if offered.elicitation {
            capabilities.insert("elicitation".to_owned(), json!({"form": {}, "url": {}}));
        }
        if offered.sampling {
            capabilities.insert("sampling".to_owned(), json!({}));
        }
        if offered.roots {
            capabilities.insert("roots".to_owned(), json!({}));
        }
    }
    if tasks {
        capabilities.insert(
            "extensions".to_owned(),
            json!({"io.modelcontextprotocol/tasks": {}}),
        );
    }
    Value::Object(capabilities)
}

/// The `inputResponses` for `requests` (a map of key to `{method, params}`), or why the call
/// cannot go on.
pub(crate) async fn answer(
    input: Option<&Arc<dyn InputHandler>>,
    requests: &Value,
) -> Result<Value, McpError> {
    let mut responses = Map::new();
    let Some(requests) = requests.as_object() else {
        return Ok(Value::Object(responses));
    };
    for (key, request) in requests {
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let answered = match input {
            Some(handler) if handler.capabilities().allows(method) => {
                handler.handle(method, &params).await
            }
            _ => None,
        };
        let Some(answered) = answered else {
            return Err(McpError::Tool(format!(
                "the tool needs more input from the client ({}), which this app cannot give",
                if method.is_empty() {
                    "an unnamed request"
                } else {
                    method
                }
            )));
        };
        responses.insert(key.clone(), answered);
    }
    Ok(Value::Object(responses))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(InputCapabilities, Option<Value>);

    #[async_trait]
    impl InputHandler for Fixed {
        fn capabilities(&self) -> InputCapabilities {
            self.0
        }
        async fn handle(&self, _: &str, _: &Value) -> Option<Value> {
            self.1.clone()
        }
    }

    #[test]
    fn capabilities_name_what_the_host_answers_and_the_tasks_extension() {
        assert_eq!(capabilities_json(None, false), json!({}));
        assert_eq!(
            capabilities_json(None, true),
            json!({"extensions": {"io.modelcontextprotocol/tasks": {}}})
        );
        let handler: Arc<dyn InputHandler> = Arc::new(Fixed(
            InputCapabilities {
                elicitation: true,
                ..InputCapabilities::default()
            },
            None,
        ));
        let declared = capabilities_json(Some(&handler), false);
        assert!(declared.get("elicitation").is_some());
        assert!(declared.get("sampling").is_none() && declared.get("roots").is_none());
    }

    #[tokio::test]
    async fn requests_are_answered_by_key_and_only_when_declared() {
        let handler: Arc<dyn InputHandler> = Arc::new(Fixed(
            InputCapabilities {
                elicitation: true,
                ..InputCapabilities::default()
            },
            Some(json!({"action": "accept", "content": {"name": "octocat"}})),
        ));
        let requests =
            json!({"login": {"method": "elicitation/create", "params": {"message": "?"}}});
        let responses = answer(Some(&handler), &requests).await.unwrap();
        assert_eq!(responses["login"]["content"]["name"], "octocat");

        // Sampling was not declared, so even a willing handler is not asked.
        let sampling = json!({"s": {"method": "sampling/createMessage", "params": {}}});
        let error = answer(Some(&handler), &sampling).await.unwrap_err();
        assert!(
            error.to_string().contains("sampling/createMessage"),
            "{error}"
        );
        // Nobody to ask.
        assert!(answer(None, &requests).await.is_err());
        // A handler that declines ends the call.
        let declining: Arc<dyn InputHandler> = Arc::new(Fixed(
            InputCapabilities {
                elicitation: true,
                ..InputCapabilities::default()
            },
            None,
        ));
        assert!(answer(Some(&declining), &requests).await.is_err());
        // Nothing asked, nothing answered.
        assert_eq!(answer(None, &json!({})).await.unwrap(), json!({}));
    }
}
