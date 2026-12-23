//! `sendril config refresh`: asks the model servers for their models and adds what the config file
//! lacks. A key or table that is already there is never changed or removed.

use std::path::Path;

use sendril_llm::{
    LOCAL_SERVERS, LlmProbeTransport, LocalServer, WireProtocol, find_local_servers,
};
use tokio_util::sync::CancellationToken;
use toml_edit::{DocumentMut, Item, Table, value};

use crate::config::{ConfigFile, Endpoint, Environment, Protocol, Settings};
use crate::error::ConfigError;

/// Ports asked besides `sendril_llm::LOCAL_SERVERS`: a second oMLX, and vLLM, which shares its
/// port with oMLX (listed for macOS only).
const EXTRA_PORTS: &[(&str, &str)] = &[("oMLX", "8001"), ("vLLM", "8000")];

/// The settings that are on or off, all off in a new file.
const SWITCHES: &[&str] = &[
    "native_tools",
    "allow_edits",
    "allow_exec",
    "unsandboxed",
    "allow_secrets",
    "web",
    "sub_agents",
    "auto_approve",
    "plan",
    "vision",
];

/// The start of a new file: what each setting does, the ones without a default commented out.
const TEMPLATE: &str = "\
# sendril settings. Flags win over environment variables, which win over this file.
# `sendril config refresh` adds new models and missing settings; it changes nothing that is here.
#
# Used when no profile or flag says otherwise; unset ones have no limit or are not used.
# base_url = \"http://127.0.0.1:11434/v1\"
# model = \"name\"
# api_key_env = \"OPENAI_API_KEY\"   # the variable that holds the key, never the key
# timeout = 600                    # seconds for a whole run
# max_steps = 100                  # model calls with tool calls
# context_window = 32768           # default: what the endpoint reports
# search_url = \"http://127.0.0.1:8888\"   # SearXNG, for web searches
# mcp = \"mcp.json\"                 # MCP servers, relative to this folder
# skill_list = false               # no skill names in the prompt; the model searches them
#
# More servers for `config refresh` to ask:
# [[endpoints]]
# name = \"spark1-vllm\"            # its profiles are called spark1-vllm/MODEL
# protocol = \"openai\"             # openai, responses, anthropic, gemini or ollama
# base_url = \"http://127.0.0.1:8888/v1\"
# api_key_env = \"UNSLOTH_API_KEY\"
#
# Rules for single calls (also in a profile): deny wins over ask, ask over allow.
# [[permissions]]
# tool = \"exec\"                   # a tool name; * matches any text
# pattern = \"git status*\"         # a path, command line or URL; without one, every call
# permission = \"allow\"            # allow, ask or deny
#
# Teams for --team (or team = \"NAME\"): a leader that delegates to members, each on a profile.
# calls_per_machine = 1            # model calls at once per host
# [teams.balanced]
# lead = \"spark1-vllm/glm\"
# [teams.balanced.members]           # an agent file or architect, executor, reviewer, tester
# reviewer = \"omlx/qwen3-coder\"
# executor = [\"spark2/qwen3-coder\", \"ollama/devstral\"]   # any free one
#
# What the agent may do. Any of these may also be set in a profile.
";

/// A server's models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// What people call the server.
    pub server: String,
    /// Its base URL, ending in `/v1`.
    pub base_url: String,
    /// The variable that holds its key.
    pub api_key_env: Option<String>,
    /// The chat models it lists.
    pub models: Vec<String>,
    /// The protocol its profiles are given.
    pub protocol: Protocol,
}

/// Whether a model is for chatting, by its name: embedding, reranking and speech models are not.
fn chats(model: &str) -> bool {
    let name = model.to_ascii_lowercase();
    ![
        "embed",
        "rerank",
        "whisper",
        "tts",
        "bge-",
        "transcribe",
        "parakeet",
        "snac",
    ]
    .iter()
    .any(|word| name.contains(word))
}

/// `url` without a trailing `/` or `/v1`, to tell two spellings of one endpoint apart.
fn root(url: &str) -> &str {
    let url = url.trim_end_matches('/');
    url.strip_suffix("/v1").unwrap_or(url)
}

/// The known local servers and the extra ports.
fn local_candidates(urls: &[String]) -> Vec<LocalServer<'_>> {
    let mut servers: Vec<LocalServer<'_>> = LOCAL_SERVERS
        .iter()
        .filter(|server| server.runs_on(std::env::consts::OS))
        .copied()
        .collect();
    let openai = LOCAL_SERVERS
        .iter()
        .find(|server| server.path == "/v1/models");
    if let Some(shape) = openai {
        for ((name, _), url) in EXTRA_PORTS.iter().zip(urls) {
            if !servers.iter().any(|server| server.base_url == url) {
                servers.push(LocalServer {
                    name,
                    base_url: url,
                    os: None,
                    ..*shape
                });
            }
        }
    }
    servers
}

/// Asks the local servers and the file's `[[endpoints]]`; those that do not answer are left out,
/// and a note says which of the file's own did not.
pub async fn discover(
    file: &ConfigFile,
    env: &dyn Environment,
    transport: &dyn LlmProbeTransport,
) -> (Vec<Listing>, Vec<String>) {
    let cancellation = CancellationToken::new();
    let extra: Vec<String> = EXTRA_PORTS
        .iter()
        .map(|(_, port)| format!("http://127.0.0.1:{port}"))
        .collect();
    let listed: Vec<&str> = file
        .endpoints
        .iter()
        .map(|endpoint| root(&endpoint.base_url))
        .collect();
    let mut found: Vec<Listing> =
        find_local_servers(&local_candidates(&extra), transport, &cancellation)
            .await
            .into_iter()
            // A listed endpoint is asked with its own key below.
            .filter(|server| !listed.contains(&root(&server.base_url)))
            .map(|server| Listing {
                server: server.name,
                base_url: format!("{}/v1", server.base_url),
                api_key_env: None,
                protocol: Protocol::Openai,
                models: server
                    .models
                    .into_iter()
                    .filter(|model| chats(model))
                    .collect(),
            })
            .collect();
    let mut notes = Vec::new();
    for endpoint in &file.endpoints {
        match ask(endpoint, env, transport, &cancellation).await {
            Ok(listing) => found.push(listing),
            Err(reason) => notes.push(format!("{}: {reason}", endpoint.base_url)),
        }
    }
    (found, notes)
}

/// The models of one endpoint the file lists.
async fn ask(
    endpoint: &Endpoint,
    env: &dyn Environment,
    transport: &dyn LlmProbeTransport,
    cancellation: &CancellationToken,
) -> Result<Listing, String> {
    let settings = Settings {
        base_url: endpoint.base_url.clone(),
        model: "model-list".to_owned(),
        api_key_env: endpoint.api_key_env.clone(),
        protocol: endpoint
            .protocol
            .map(Protocol::wire)
            .or_else(|| WireProtocol::detect(&endpoint.base_url))
            .unwrap_or_default(),
        ..Settings::default()
    };
    let key = crate::config::api_key(&settings, env).map_err(|error| error.to_string())?;
    let request =
        crate::endpoint::request(&settings, key.as_deref()).map_err(|error| error.to_string())?;
    let models = transport
        .discover_models(&request, cancellation)
        .await
        .map_err(|error| format!("no model list ({error})"))?
        .ok_or("it has no model list")?;
    let protocol = endpoint.protocol.unwrap_or(match settings.protocol {
        WireProtocol::AnthropicMessages => Protocol::Anthropic,
        WireProtocol::Gemini => Protocol::Gemini,
        WireProtocol::OpenAiResponses => Protocol::Responses,
        WireProtocol::Ollama => Protocol::Ollama,
        WireProtocol::OpenAiChat => Protocol::Openai,
    });
    Ok(Listing {
        server: endpoint
            .name
            .clone()
            .unwrap_or_else(|| "endpoint".to_owned()),
        protocol,
        base_url: format!("{}/v1", root(&endpoint.base_url)),
        api_key_env: endpoint.api_key_env.clone(),
        models: sendril_llm::bounded_model_ids(models)
            .into_iter()
            .filter(|model| chats(model))
            .collect(),
    })
}

/// The new text of the config file and what changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    /// The file's text.
    pub text: String,
    /// Profiles added, by name.
    pub added: Vec<String>,
    /// Profiles whose server answered but no longer lists their model.
    pub gone: Vec<String>,
}

/// Adds the missing switches and a profile for each model that has none to `old` (`None` when
/// there is no file yet).
pub fn merge(old: Option<&str>, found: &[Listing], path: &Path) -> Result<Merged, ConfigError> {
    let file = ConfigFile::parse(old.unwrap_or(""), path)?;
    let invalid = |message: String| ConfigError::Invalid {
        path: path.display().to_string(),
        message,
    };
    let mut document: DocumentMut = old
        .unwrap_or_default()
        .parse()
        .map_err(|error: toml_edit::TomlError| invalid(error.to_string()))?;
    for name in SWITCHES {
        if !document.contains_key(name) {
            document.insert(name, value(false));
        }
    }

    let mut names: Vec<String> = file.profiles.keys().cloned().collect();
    let has = |base_url: &str, model: &str| {
        file.profiles.values().any(|profile| {
            profile
                .base_url
                .as_deref()
                .or(file.defaults.base_url.as_deref())
                .is_some_and(|url| root(url) == root(base_url))
                && profile.model.as_deref() == Some(model)
        })
    };
    let mut added = Vec::new();
    for listing in found {
        for model in &listing.models {
            if has(&listing.base_url, model) {
                continue;
            }
            let plain = format!("{}/{model}", slug(&listing.server));
            let name = std::iter::once(plain.clone())
                .chain((2..).map(|number| format!("{plain}-{number}")))
                .find(|name| !names.contains(name))
                .unwrap_or(plain);
            let mut table = Table::new();
            table.insert("base_url", value(listing.base_url.as_str()));
            table.insert("model", value(model.as_str()));
            table.insert("protocol", value(listing.protocol.name()));
            if let Some(variable) = &listing.api_key_env {
                table.insert("api_key_env", value(variable.as_str()));
            }
            let profiles = document.entry("profiles").or_insert_with(|| {
                let mut profiles = Table::new();
                profiles.set_implicit(true);
                Item::Table(profiles)
            });
            let profiles = profiles
                .as_table_mut()
                .ok_or_else(|| invalid("profiles is not written as tables".to_owned()))?;
            profiles.insert(&name, Item::Table(table));
            names.push(name.clone());
            added.push(name);
        }
    }
    // A new file starts on the first model found that runs here: Ollama's `cloud` models would
    // send the workspace elsewhere without anyone having chosen that.
    if old.is_none()
        && let Some(first) = added.iter().find(|name| !name.ends_with("cloud"))
    {
        document.insert("default_profile", value(first.as_str()));
    }

    let gone = file
        .profiles
        .iter()
        .filter(|(_, profile)| {
            let (Some(url), Some(model)) = (&profile.base_url, &profile.model) else {
                return false;
            };
            found.iter().any(|listing| {
                root(&listing.base_url) == root(url) && !listing.models.contains(model)
            })
        })
        .map(|(name, _)| name.clone())
        .collect();
    let body = document.to_string();
    let text = match old {
        Some(_) => body,
        None => format!("{TEMPLATE}{body}"),
    };
    // Never leave behind a file the next run cannot read.
    ConfigFile::parse(&text, path)?;
    Ok(Merged { text, added, gone })
}

/// A server's name as part of a profile name.
fn slug(server: &str) -> String {
    server
        .split_whitespace()
        .next()
        .unwrap_or("endpoint")
        .to_ascii_lowercase()
}

/// Discovers and writes the file at `path`; the lines say what happened.
pub async fn refresh(
    path: &Path,
    env: &dyn Environment,
    transport: &dyn LlmProbeTransport,
) -> Result<Vec<String>, ConfigError> {
    let unwritable = |error: std::io::Error| ConfigError::Unwritable {
        path: path.display().to_string(),
        message: error.to_string(),
    };
    let old = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(ConfigError::Unreadable {
                path: path.display().to_string(),
                message: error.to_string(),
            });
        }
    };
    // An unreadable file is reported before anything is asked.
    let file = ConfigFile::parse(old.as_deref().unwrap_or(""), path)?;
    let (found, notes) = discover(&file, env, transport).await;
    let merged = merge(old.as_deref(), &found, path)?;
    let mut lines: Vec<String> = found
        .iter()
        .map(|listing| {
            format!(
                "{} at {}: {} model(s)",
                listing.server,
                listing.base_url,
                listing.models.len()
            )
        })
        .collect();
    lines.extend(notes);
    if found.is_empty() {
        lines.push("no model server answered".to_owned());
    }
    lines.extend(
        merged
            .added
            .iter()
            .map(|name| format!("added profile {name}")),
    );
    lines.extend(
        merged
            .gone
            .iter()
            .map(|name| format!("profile {name}: its server no longer lists the model")),
    );
    if old.as_deref() == Some(merged.text.as_str()) {
        lines.push(format!("{} is up to date", path.display()));
        return Ok(lines);
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(unwritable)?;
    }
    // Written beside it and renamed, so a failed write leaves the old file.
    let partial = path.with_extension("toml.new");
    std::fs::write(&partial, &merged.text).map_err(unwritable)?;
    std::fs::rename(&partial, path).map_err(unwritable)?;
    lines.push(format!("wrote {}", path.display()));
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(models: &[&str]) -> Listing {
        Listing {
            server: "oMLX".into(),
            base_url: "http://127.0.0.1:8001/v1".into(),
            api_key_env: None,
            protocol: Protocol::Openai,
            models: models.iter().map(|model| (*model).to_owned()).collect(),
        }
    }

    fn parsed(text: &str) -> ConfigFile {
        ConfigFile::parse(text, Path::new("c.toml")).expect("valid")
    }

    #[test]
    fn a_new_file_holds_every_switch_off_and_a_profile_per_model() {
        let merged = merge(None, &[listing(&["a", "b.1"])], Path::new("c.toml")).expect("merged");
        let file = parsed(&merged.text);
        assert_eq!(file.default_profile.as_deref(), Some("omlx/a"));
        assert_eq!(merged.added, ["omlx/a", "omlx/b.1"]);
        assert_eq!(file.profiles["omlx/b.1"].model.as_deref(), Some("b.1"));
        assert_eq!(file.defaults.allow_exec, Some(false));
        assert!(merged.text.contains("# timeout = 600"), "{}", merged.text);
    }

    #[test]
    fn a_refresh_keeps_what_was_changed_and_adds_only_what_is_missing() {
        let old = "# mine\nallow_edits = true # keep\n\n[profiles.fast]\n\
                   base_url = \"http://127.0.0.1:8001\"\nmodel = \"a\"\nnative_tools = true\n\n\
                   [profiles.old]\nbase_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"z\"\n";
        let merged =
            merge(Some(old), &[listing(&["a", "c"])], Path::new("c.toml")).expect("merged");
        assert!(
            merged.text.contains("# mine\nallow_edits = true # keep"),
            "{}",
            merged.text
        );
        let file = parsed(&merged.text);
        assert_eq!(file.defaults.allow_edits, Some(true));
        assert_eq!(file.default_profile, None, "only a new file picks one");
        assert_eq!(merged.added, ["omlx/c"]);
        assert_eq!(merged.gone, ["old"]);
        assert_eq!(file.profiles["fast"].native_tools, Some(true));
        let again = merge(
            Some(&merged.text),
            &[listing(&["a", "c"])],
            Path::new("c.toml"),
        )
        .expect("merged");
        assert_eq!(again.text, merged.text);
    }

    #[test]
    fn a_cloud_model_is_never_picked_as_the_default() {
        let merged = merge(None, &[listing(&["a:cloud", "b"])], Path::new("c.toml")).expect("ok");
        assert_eq!(
            parsed(&merged.text).default_profile.as_deref(),
            Some("omlx/b")
        );
        let only = merge(None, &[listing(&["gpt-cloud"])], Path::new("c.toml")).expect("ok");
        assert_eq!(parsed(&only.text).default_profile, None);
    }

    #[test]
    fn a_named_endpoint_gives_its_profiles_its_name_and_protocol() {
        let mut spark = listing(&["glm"]);
        spark.server = "spark1-vllm".into();
        spark.base_url = "http://spark1:8000/v1".into();
        spark.protocol = Protocol::Anthropic;
        let merged = merge(None, &[spark], Path::new("c.toml")).expect("merged");
        assert_eq!(merged.added, ["spark1-vllm/glm"]);
        let profile = &parsed(&merged.text).profiles["spark1-vllm/glm"];
        assert_eq!(profile.protocol, Some(Protocol::Anthropic));
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        assert!(merge(Some("allow_edit = true"), &[], Path::new("c.toml")).is_err());
    }

    #[test]
    fn models_that_do_not_chat_are_skipped() {
        for name in [
            "nomic-embed-text",
            "bge-m3",
            "whisper-1",
            "Qwen3-Reranker",
            "parakeet-tdt",
        ] {
            assert!(!chats(name), "{name}");
        }
        assert!(chats("Muse-Glimmer-30B"));
    }
}
