//! `--mcp FILE`: the MCP servers of a run, from the file the person names. Nothing is read from
//! the workspace by itself: a server is a program that runs with the person's rights, outside the
//! command sandbox, and inherits the environment.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sendril_agent::SourceRegistry;
use sendril_mcp::{
    HttpConfig, HttpTransport, McpHandle, Policy, SourceStatus, StdioConfig, StdioTransport,
    Transport, TransportFactory, spawn_source,
};
use serde::Deserialize;

use crate::config::Environment;
use crate::error::ConfigError;

/// Longest a server may take to connect and list its tools.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct File {
    mcp_servers: BTreeMap<String, Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    cwd: Option<PathBuf>,
    url: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    trusted: bool,
}

/// How one server is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A program spoken to over its standard streams.
    Stdio(StdioConfig),
    /// A streamable HTTP endpoint.
    Http {
        /// Its address.
        url: String,
        /// Headers sent with every request.
        headers: Vec<(String, String)>,
    },
}

/// One server of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// The namespace of its tools.
    pub name: String,
    /// Whether its read-only tools may run unasked.
    pub trusted: bool,
    /// How it is reached.
    pub target: Target,
}

/// `value` with every `${NAME}` replaced by the environment variable.
fn expanded(value: &str, env: &dyn Environment) -> Result<String, ConfigError> {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        let Some(length) = rest[start + 2..].find('}') else {
            break;
        };
        let name = &rest[start + 2..start + 2 + length];
        out.push_str(&rest[..start]);
        out.push_str(
            &env.get(name)
                .ok_or_else(|| ConfigError::NoVariable(name.to_owned()))?,
        );
        rest = &rest[start + 2 + length + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn expanded_all(
    values: BTreeMap<String, String>,
    env: &dyn Environment,
) -> Result<Vec<(String, String)>, ConfigError> {
    values
        .into_iter()
        .map(|(name, value)| Ok((name, expanded(&value, env)?)))
        .collect()
}

/// The servers of the file's text; `path` names it in errors, `workspace` is where programs
/// start unless they say otherwise.
pub fn parse(
    text: &str,
    path: &Path,
    workspace: &Path,
    env: &dyn Environment,
) -> Result<Vec<Server>, ConfigError> {
    let invalid = |message: String| ConfigError::Invalid {
        path: path.display().to_string(),
        message,
    };
    let file: File = serde_json::from_str(text).map_err(|error| invalid(error.to_string()))?;
    file.mcp_servers
        .into_iter()
        .map(|(name, entry)| {
            let target = match (entry.command, entry.url) {
                (Some(command), None) => Target::Stdio(StdioConfig {
                    command,
                    args: entry.args,
                    env: expanded_all(entry.env, env)?,
                    cwd: Some(entry.cwd.unwrap_or_else(|| workspace.to_path_buf())),
                }),
                (None, Some(url)) => Target::Http {
                    url,
                    headers: expanded_all(entry.headers, env)?,
                },
                _ => {
                    return Err(invalid(format!(
                        "server {name:?} needs either \"command\" or \"url\""
                    )));
                }
            };
            Ok(Server {
                name,
                trusted: entry.trusted,
                target,
            })
        })
        .collect()
}

/// Reads the file at `path`.
pub fn load(
    path: &Path,
    workspace: &Path,
    env: &dyn Environment,
) -> Result<Vec<Server>, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|error| ConfigError::Unreadable {
        path: path.display().to_string(),
        message: error.to_string(),
    })?;
    parse(&text, path, workspace, env)
}

fn factory(target: Target) -> TransportFactory {
    Arc::new(move || {
        let target = target.clone();
        Box::pin(async move {
            Ok(match target {
                Target::Stdio(config) => {
                    Arc::new(StdioTransport::spawn(&config)?) as Arc<dyn Transport>
                }
                Target::Http { url, headers } => {
                    Arc::new(HttpTransport::new(HttpConfig { url, headers }))
                }
            })
        })
    })
}

/// The connected servers of a run.
#[derive(Default)]
pub struct Servers {
    /// Their tools.
    pub sources: Arc<SourceRegistry>,
    handles: Vec<McpHandle>,
    /// One line for each server: what it offers, or why it offers nothing.
    pub report: Vec<String>,
}

impl Servers {
    /// Connects to every server; one that fails is reported and left out.
    pub async fn connect(servers: Vec<Server>) -> Self {
        let mut connected = Self::default();
        for server in servers {
            let name = server.name.clone();
            let handle = spawn_source(
                &server.name,
                server.trusted,
                factory(server.target),
                Arc::clone(&connected.sources),
                Policy::default(),
            );
            let mut status = handle.watch();
            let settled = tokio::time::timeout(
                CONNECT_TIMEOUT,
                status.wait_for(|status| {
                    matches!(
                        status,
                        SourceStatus::Connected { .. } | SourceStatus::Unavailable { .. }
                    )
                }),
            )
            .await;
            connected
                .report
                .push(match settled.as_ref().map(|r| r.as_deref()) {
                    Ok(Ok(SourceStatus::Connected { tools })) => {
                        format!("MCP server {name}: {tools} tools")
                    }
                    Ok(Ok(SourceStatus::Unavailable { reason })) => {
                        format!("MCP server {name} is not available: {reason}")
                    }
                    _ => format!("MCP server {name} did not connect in time"),
                });
            drop(settled);
            connected.handles.push(handle);
        }
        connected
    }

    /// Stops the servers and their processes.
    pub async fn shutdown(self) {
        for handle in self.handles {
            handle.shutdown().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    struct Env(HashMap<&'static str, &'static str>);

    impl Environment for Env {
        fn get(&self, name: &str) -> Option<String> {
            self.0.get(name).map(|value| (*value).to_owned())
        }
    }

    fn read(text: &str) -> Result<Vec<Server>, ConfigError> {
        let env = Env(HashMap::from([("TOKEN", "s3cret")]));
        parse(text, Path::new("mcp.json"), Path::new("work"), &env)
    }

    #[test]
    fn programs_and_addresses_are_read_and_variables_filled_in() {
        let servers = read(
            r#"{"mcpServers": {
                "files": {"command": "srv", "args": ["-v"], "env": {"KEY": "${TOKEN}"}},
                "web": {"url": "https://x.example/mcp", "trusted": true,
                        "headers": {"Authorization": "Bearer ${TOKEN}"}}
            }}"#,
        )
        .expect("servers");
        assert_eq!(servers[0].name, "files");
        assert!(!servers[0].trusted);
        let Target::Stdio(config) = &servers[0].target else {
            panic!("a program");
        };
        assert_eq!(config.env, [("KEY".to_owned(), "s3cret".to_owned())]);
        assert_eq!(config.cwd.as_deref(), Some(Path::new("work")));
        assert!(servers[1].trusted);
        assert!(matches!(
            &servers[1].target,
            Target::Http { headers, .. } if headers[0].1 == "Bearer s3cret"
        ));
    }

    #[test]
    fn a_wrong_file_and_an_unset_variable_are_errors() {
        for wrong in [
            "{}",
            r#"{"mcpServers": {"a": {}}}"#,
            r#"{"mcpServers": {"a": {"command": "x", "url": "y"}}}"#,
        ] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
        assert_eq!(
            read(r#"{"mcpServers": {"a": {"command": "x", "env": {"K": "${NOPE}"}}}}"#),
            Err(ConfigError::NoVariable("NOPE".into()))
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_is_connected_and_a_missing_one_is_reported() {
        // A minimal server with the `initialize` handshake.
        let script = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) r='{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"t","version":"1"}}' ;;
    *'"method":"tools/list"'*) r='{"tools":[{"name":"echo","description":"Echoes.","inputSchema":{"type":"object"}}]}' ;;
    *) [ -n "$id" ] && printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"no"}}\n' "$id"; continue ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$r"
done"#;
        let program = |name: &str, command: &str, args: Vec<String>| Server {
            name: name.into(),
            trusted: false,
            target: Target::Stdio(StdioConfig {
                command: command.into(),
                args,
                env: Vec::new(),
                cwd: None,
            }),
        };
        let servers = Servers::connect(vec![
            program("ok", "sh", vec!["-c".into(), script.into()]),
            program("gone", "sendril-no-such-program", Vec::new()),
        ])
        .await;
        assert_eq!(servers.report[0], "MCP server ok: 1 tools");
        assert!(
            servers.report[1].contains("not available"),
            "{:?}",
            servers.report
        );
        servers.shutdown().await;
    }
}
