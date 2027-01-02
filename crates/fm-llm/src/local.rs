//! The model servers that usually run on this machine, and finding the ones that answer. Only
//! model lists are asked for, at numeric loopback addresses; no prompt and no key is sent.

use std::time::Duration;

use futures::future::join_all;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{LlmPreset, LlmProbeTransport};

/// Longest a server is waited for: a local one answers at once.
pub const LOCAL_PROBE_TIMEOUT: Duration = Duration::from_millis(450);
/// Most models kept from one server.
pub const MAX_MODELS: usize = 256;
/// Longest model name kept, in bytes.
const MAX_MODEL_BYTES: usize = 512;

/// A server's usual address and the shape of its model list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalServer<'a> {
    /// The kind of server.
    pub kind: LlmPreset,
    /// What people call it.
    pub name: &'a str,
    /// Its default address, without `/v1`.
    pub base_url: &'a str,
    /// The path of the model list.
    pub path: &'a str,
    /// The only operating system it runs on, as [`std::env::consts::OS`] names it.
    pub os: Option<&'a str>,
    /// The field of the answer that holds the list.
    pub list_field: &'a str,
    /// The field of an entry that holds the model's name.
    pub model_field: &'a str,
}

const fn openai(
    kind: LlmPreset,
    name: &'static str,
    base_url: &'static str,
) -> LocalServer<'static> {
    LocalServer {
        kind,
        name,
        base_url,
        path: "/v1/models",
        os: None,
        list_field: "data",
        model_field: "id",
    }
}

/// The known servers at their default ports. Two servers can share a port; the answer's
/// `owned_by` then tells them apart (see [`LocalServer::name_in`]).
pub const LOCAL_SERVERS: &[LocalServer<'static>] = &[
    LocalServer {
        kind: LlmPreset::Ollama,
        name: "Ollama",
        base_url: "http://127.0.0.1:11434",
        path: "/api/tags",
        os: None,
        list_field: "models",
        model_field: "name",
    },
    openai(LlmPreset::LmStudio, "LM Studio", "http://127.0.0.1:1234"),
    LocalServer {
        os: Some("macos"),
        ..openai(LlmPreset::Omlx, "oMLX", "http://127.0.0.1:8000")
    },
    openai(
        LlmPreset::OpenAiCompatible,
        "llama-server or mlx_lm.server",
        "http://127.0.0.1:8080",
    ),
    openai(LlmPreset::MlxServe, "mlx-serve", "http://127.0.0.1:11234"),
    openai(LlmPreset::OpenAiCompatible, "Jan", "http://127.0.0.1:1337"),
    openai(
        LlmPreset::Unsloth,
        "Unsloth Studio",
        "http://127.0.0.1:8888",
    ),
    openai(LlmPreset::Sglang, "SGLang", "http://127.0.0.1:30000"),
];

impl LocalServer<'_> {
    /// Whether this server exists on `os`.
    #[must_use]
    pub fn runs_on(&self, os: &str) -> bool {
        self.os.is_none_or(|only| only == os)
    }

    /// The models in the answer to the model list request; `None` when it is not one.
    #[must_use]
    pub fn models_in(&self, body: &[u8]) -> Option<Vec<String>> {
        let value: Value = serde_json::from_slice(body).ok()?;
        Some(bounded_model_ids(
            value
                .get(self.list_field)?
                .as_array()?
                .iter()
                .filter_map(|entry| entry.get(self.model_field)?.as_str())
                .map(str::to_owned)
                .collect(),
        ))
    }

    /// The server's name, taken from the list's `owned_by` when that says which one answered.
    #[must_use]
    pub fn name_in(&self, body: &[u8]) -> String {
        let owner = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|value| {
                value
                    .pointer("/data/0/owned_by")?
                    .as_str()
                    .map(str::to_owned)
            });
        match owner.as_deref() {
            Some("omlx") => "oMLX",
            Some("vllm") => "vLLM",
            Some("sglang") => "SGLang",
            Some("llamacpp") => "llama-server",
            _ => self.name,
        }
        .to_owned()
    }
}

/// Model names sorted, without repeats, empty or oversized ones, and at most 256 of them.
#[must_use]
pub fn bounded_model_ids(mut models: Vec<String>) -> Vec<String> {
    models.retain(|model| !model.trim().is_empty() && model.len() <= MAX_MODEL_BYTES);
    models.sort();
    models.dedup();
    models.truncate(MAX_MODELS);
    models
}

/// A server that answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundServer {
    /// The kind of server.
    pub kind: LlmPreset,
    /// What people call it.
    pub name: String,
    /// Its address, without `/v1`.
    pub base_url: String,
    /// The models it lists.
    pub models: Vec<String>,
}

/// Asks every server of `servers` for its models, all at once, and returns those that answered,
/// in the order given. The caller chooses the list and so which addresses are contacted.
pub async fn find_local_servers(
    servers: &[LocalServer<'_>],
    transport: &dyn LlmProbeTransport,
    cancellation: &CancellationToken,
) -> Vec<FoundServer> {
    let found = join_all(servers.iter().map(|server| async {
        let url = format!("{}{}", server.base_url.trim_end_matches('/'), server.path);
        let body = transport
            .probe_local(&url, LOCAL_PROBE_TIMEOUT, cancellation)
            .await?;
        Some(FoundServer {
            kind: server.kind,
            name: server.name_in(&body),
            base_url: server.base_url.to_owned(),
            models: server.models_in(&body)?,
        })
    }))
    .await;
    found.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_lists_are_read_bounded_and_say_who_answered() {
        let server = LOCAL_SERVERS
            .iter()
            .find(|server| server.base_url.ends_with(":8000"))
            .expect("a server on 8000");
        let body = br#"{"data":[{"id":"b","owned_by":"vllm"},{"id":"a"},{"id":"a"},{"id":" "}]}"#;
        assert_eq!(server.models_in(body).expect("models"), ["a", "b"]);
        assert_eq!(server.name_in(body), "vLLM");
        assert_eq!(server.name_in(b"{}"), "oMLX");
        assert!(server.models_in(b"not json").is_none());
        assert!(!server.runs_on("linux"));
    }

    #[test]
    fn every_known_server_is_a_numeric_loopback_address_and_the_ports_are_unique() {
        let mut ports = Vec::new();
        for server in LOCAL_SERVERS {
            let port = server
                .base_url
                .strip_prefix("http://127.0.0.1:")
                .expect("loopback");
            assert!(!ports.contains(&port), "{port}");
            ports.push(port);
        }
    }
}
