//! MCP servers the agent may use as tool sources (task 0370). A server is code the person did not
//! write, so a new one is off until they turn it on, and trust is their explicit choice. Secrets
//! (environment values, HTTP credentials) are never stored here: each is a reference to the
//! credential store, which holds the value.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Most servers kept.
pub const MAX_MCP_SERVERS: usize = 32;
/// Longest server name, in characters.
pub const MAX_MCP_NAME_CHARS: usize = 32;
/// How long a call of a server may stay silent before it is given up, by default, in seconds. A
/// server that reports progress can work longer.
pub const DEFAULT_MCP_CALL_TIMEOUT_SECS: u32 = 60;
/// Shortest and longest accepted timeout, in seconds.
pub const MIN_MCP_CALL_TIMEOUT_SECS: u32 = 5;
/// See [`MIN_MCP_CALL_TIMEOUT_SECS`].
pub const MAX_MCP_CALL_TIMEOUT_SECS: u32 = 1800;

/// Source tools (from MCP servers and plugins) above which the assistants see only a search over
/// them, by default (task 0470).
pub const DEFAULT_MCP_TOOL_SEARCH_THRESHOLD: u32 = 40;
/// Highest accepted threshold; 0 never hides the tools.
pub const MAX_MCP_TOOL_SEARCH_THRESHOLD: u32 = 1000;

const fn default_call_timeout_secs() -> u32 {
    DEFAULT_MCP_CALL_TIMEOUT_SECS
}

/// Longest command, URL, argument or variable name, in characters.
const MAX_MCP_TEXT_CHARS: usize = 2048;
/// Most arguments, environment values or headers per server.
const MAX_MCP_ENTRIES: usize = 32;

/// A named secret value: the variable or header it is for, and where the credential store holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpSecretSetting {
    /// The environment variable (stdio) or header (HTTP) the value goes into.
    pub name: String,
    /// The credential store's reference to the value.
    pub secret: Uuid,
}

/// How the server is reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum McpTransportSettings {
    /// A program the backend starts; it talks over its standard input and output.
    Stdio {
        /// The program.
        command: String,
        /// Its arguments.
        #[serde(default)]
        args: Vec<String>,
        /// Environment values for the program, kept in the credential store.
        #[serde(default)]
        env: Vec<McpSecretSetting>,
    },
    /// A server reached over streamable HTTP.
    Http {
        /// The endpoint.
        url: String,
        /// Headers sent with every request (an authorisation token), kept in the credential store.
        #[serde(default)]
        headers: Vec<McpSecretSetting>,
    },
}

/// One configured MCP server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerSettings {
    /// Names its tools (`<name>__<tool>` to the model): letters, digits, `_` and `-`.
    pub name: String,
    /// How to reach it.
    pub transport: McpTransportSettings,
    /// Whether the app connects to it. Off for a new server.
    #[serde(default)]
    pub enabled: bool,
    /// Whether its read-only tools may run without asking. Off until the person says so.
    #[serde(default)]
    pub trusted: bool,
    /// How long a call may stay silent before it is given up, in seconds: progress the server
    /// reports starts the wait over.
    #[serde(default = "default_call_timeout_secs")]
    pub call_timeout_secs: u32,
}

impl McpServerSettings {
    /// The credential references this server holds, so that deleting the server can delete them.
    pub fn secrets(&self) -> impl Iterator<Item = Uuid> + '_ {
        let (env, headers): (&[McpSecretSetting], &[McpSecretSetting]) = match &self.transport {
            McpTransportSettings::Stdio { env, .. } => (env, &[]),
            McpTransportSettings::Http { headers, .. } => (&[], headers),
        };
        env.iter().chain(headers).map(|entry| entry.secret)
    }
}

/// Whether `name` can name a server: it becomes the start of its tools' names.
pub fn is_valid_mcp_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_MCP_NAME_CHARS
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Drops servers with an unusable or repeated name, empty commands or URLs, trims and bounds the
/// rest.
pub(crate) fn sanitize_mcp_servers(servers: &mut Vec<McpServerSettings>) {
    let clean = |text: &str| -> String { text.trim().chars().take(MAX_MCP_TEXT_CHARS).collect() };
    let clean_secrets = |entries: &mut Vec<McpSecretSetting>| {
        entries.retain_mut(|entry| {
            entry.name = clean(&entry.name);
            !entry.name.is_empty()
        });
        entries.truncate(MAX_MCP_ENTRIES);
    };
    let mut seen: Vec<String> = Vec::new();
    servers.retain_mut(|server| {
        server.name = server.name.trim().to_owned();
        server.call_timeout_secs = server
            .call_timeout_secs
            .clamp(MIN_MCP_CALL_TIMEOUT_SECS, MAX_MCP_CALL_TIMEOUT_SECS);
        let usable = match &mut server.transport {
            McpTransportSettings::Stdio { command, args, env } => {
                *command = clean(command);
                args.truncate(MAX_MCP_ENTRIES);
                for arg in args.iter_mut() {
                    *arg = arg.chars().take(MAX_MCP_TEXT_CHARS).collect();
                }
                clean_secrets(env);
                !command.is_empty()
            }
            McpTransportSettings::Http { url, headers } => {
                *url = clean(url);
                clean_secrets(headers);
                !url.is_empty()
            }
        };
        let folded = server.name.to_lowercase();
        if !usable || !is_valid_mcp_name(&server.name) || seen.contains(&folded) {
            return false;
        }
        seen.push(folded);
        true
    });
    servers.truncate(MAX_MCP_SERVERS);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio(name: &str, command: &str) -> McpServerSettings {
        McpServerSettings {
            name: name.to_owned(),
            transport: McpTransportSettings::Stdio {
                command: command.to_owned(),
                args: vec![],
                env: vec![],
            },
            enabled: true,
            trusted: false,
            call_timeout_secs: DEFAULT_MCP_CALL_TIMEOUT_SECS,
        }
    }

    #[test]
    fn unusable_servers_are_dropped_and_names_are_unique_ignoring_case() {
        let mut servers = vec![
            stdio("files", " npx "),
            stdio("Files", "other"),
            stdio("bad.name", "x"),
            stdio("", "x"),
            stdio("empty", "  "),
            stdio("ok_2", "x"),
        ];
        sanitize_mcp_servers(&mut servers);
        let names: Vec<&str> = servers.iter().map(|server| server.name.as_str()).collect();
        assert_eq!(names, ["files", "ok_2"]);
        assert!(
            matches!(&servers[0].transport, McpTransportSettings::Stdio { command, .. } if command == "npx")
        );
    }

    #[test]
    fn a_server_read_from_json_is_off_and_untrusted_unless_it_says_otherwise() {
        let server: McpServerSettings = serde_json::from_str(
            r#"{"name":"s","transport":{"kind":"http","url":"https://example.com/mcp"}}"#,
        )
        .unwrap();
        assert!(!server.enabled && !server.trusted);
        assert_eq!(server.call_timeout_secs, DEFAULT_MCP_CALL_TIMEOUT_SECS);
        assert_eq!(server.secrets().count(), 0);
    }

    #[test]
    fn a_timeout_outside_the_range_is_brought_into_it() {
        let mut servers = vec![
            McpServerSettings {
                call_timeout_secs: 0,
                ..stdio("quick", "x")
            },
            McpServerSettings {
                call_timeout_secs: 999_999,
                ..stdio("slow", "x")
            },
            stdio("normal", "x"),
        ];
        sanitize_mcp_servers(&mut servers);
        let seconds: Vec<u32> = servers
            .iter()
            .map(|server| server.call_timeout_secs)
            .collect();
        assert_eq!(
            seconds,
            [
                MIN_MCP_CALL_TIMEOUT_SECS,
                MAX_MCP_CALL_TIMEOUT_SECS,
                DEFAULT_MCP_CALL_TIMEOUT_SECS
            ]
        );
    }

    #[test]
    fn the_tool_search_threshold_defaults_to_40_and_is_bounded() {
        let directory = tempfile::tempdir().unwrap();
        let store = crate::SettingsStore::new(directory.path().to_owned());
        let mut settings = crate::Settings::default();
        assert_eq!(settings.mcp_tool_search_threshold, 40);
        for (given, kept) in [(0, 0), (25, 25), (1_000_000, 1000)] {
            settings.mcp_tool_search_threshold = given;
            store.save(&settings).unwrap();
            assert_eq!(
                store.load().unwrap().settings.mcp_tool_search_threshold,
                kept
            );
        }
        // A file written before the setting existed gets the default.
        let path = store.path();
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        json.as_object_mut()
            .unwrap()
            .remove("mcpToolSearchThreshold")
            .expect("saved");
        std::fs::write(&path, json.to_string()).unwrap();
        assert_eq!(store.load().unwrap().settings.mcp_tool_search_threshold, 40);
    }

    #[test]
    fn the_secret_references_of_a_server_are_listed() {
        let id = Uuid::new_v4();
        let server = McpServerSettings {
            transport: McpTransportSettings::Http {
                url: "https://example.com".to_owned(),
                headers: vec![McpSecretSetting {
                    name: "Authorization".to_owned(),
                    secret: id,
                }],
            },
            ..stdio("s", "x")
        };
        assert_eq!(server.secrets().collect::<Vec<_>>(), [id]);
        // The settings JSON holds the reference, not a value.
        let json = serde_json::to_string(&server).unwrap();
        assert!(json.contains(&id.to_string()));
    }
}
