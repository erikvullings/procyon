//! `sendril config refresh`: asks the model servers for their models and adds what the config file
//! lacks. A key or table that is already there is never changed or removed.

use std::collections::BTreeMap;
use std::path::Path;

use console::Term;

use sendril_llm::{LOCAL_SERVERS, LlmProbeTransport, LocalServer, find_local_servers};
use tokio_util::sync::CancellationToken;
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, value};

use crate::config::{
    ConfigFile, Endpoint, Environment, Protocol, Settings, Table as Settable, root,
};
use crate::error::ConfigError;
use crate::pick::Menu;

/// Ports asked besides `sendril_llm::LOCAL_SERVERS`: a second oMLX, and vLLM, which shares its
/// port with oMLX (listed for macOS only).
const EXTRA_PORTS: &[(&str, &str)] = &[("oMLX", "8001"), ("vLLM", "8000")];

/// The settings that are on or off, all off in a new file.
const SWITCHES: &[&str] = &[
    "allow_edits",
    "allow_exec",
    "unsandboxed",
    "allow_secrets",
    "web",
    "sub_agents",
    "worktrees",
    "auto_approve",
    "plan",
    "vision",
];

/// The start of a new file: what each setting does, the ones without a default commented out.
const TEMPLATE: &str = "\
# sendril settings. Flags win over environment variables, which win over this file.
# `sendril config refresh` adds new models and missing settings, and removes the profiles of\n# models that are gone, unless you rely on them; it changes nothing else.
#
# Used when no profile or flag says otherwise; unset ones have no limit or are not used.
# base_url = \"http://127.0.0.1:11434/v1\"
# model = \"name\"
# api_key_env = \"OPENAI_API_KEY\"   # the variable that holds the key, never the key
# native_tools = true              # default: what suits the protocol
# timeout = 600                    # seconds for a whole run
# max_steps = 100                  # model calls with tool calls
# context_window = 32768           # default: what the endpoint reports
# search_url = \"http://127.0.0.1:8888\"   # SearXNG, for web searches
# mcp = \"mcp.json\"                 # MCP servers, relative to this folder
# skill_list = false               # no skill names in the prompt; the model searches them
# timing = false                   # no speeds while working, no times after a turn
#
# More servers for `config refresh` to ask:
# [[endpoints]]
# name = \"spark1-vllm\"            # its profiles are called spark1-vllm/MODEL and say endpoint = \"spark1-vllm\"
# protocol = \"openai\"             # openai, responses, anthropic, gemini or ollama
# base_url = \"http://127.0.0.1:8888/v1\"
# api_key_env = \"UNSLOTH_API_KEY\"
# api_key_file = \"~/.config/unsloth/api-key\"   # instead of a variable: the file that holds the key
#
# Rules for single calls (also in a profile): deny wins over ask, ask over allow.
# [[permissions]]
# tool = \"exec\"                   # a tool name; * matches any text
# pattern = \"git status*\"         # a path, command line or URL; without one, every call
# permission = \"allow\"            # allow, ask or deny
#
# Teams for --team (or team = \"NAME\"): a leader that delegates to members, each on a profile.
# calls_per_machine = 1            # model calls at once per host\n# A profile name may hold *: \"spark-1/*\" is whatever model that server has now.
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
    /// The file it names instead.
    pub api_key_file: Option<std::path::PathBuf>,
    /// The name of the file\'s `[[endpoints]]` entry it came from; its profiles refer to it.
    pub endpoint: Option<String>,
    /// The chat models it lists.
    pub models: Vec<String>,
    /// The other models it lists: for speech, embedding and the like.
    pub others: Vec<String>,
    /// There may be more models than these.
    pub cut: bool,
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

/// The models a server listed, the chat models first, and whether the list may have been cut short.
fn sorted(models: Vec<String>) -> (Vec<String>, Vec<String>, bool) {
    let cut = models.len() >= sendril_llm::MAX_MODELS;
    let (chat, others) = models.into_iter().partition(|model| chats(model));
    (chat, others, cut)
}

/// The server at `url`, whether it is written with a name or a number for this computer.
fn server(url: &str) -> String {
    let url = root(url);
    for name in ["://localhost", "://[::1]"] {
        if let Some((scheme, rest)) = url.split_once(name)
            && (rest.is_empty() || rest.starts_with([':', '/']))
        {
            return format!("{scheme}://127.0.0.1{rest}");
        }
    }
    url.to_owned()
}

/// Whether two names are one model: Ollama lists `x` as `x:latest`.
fn same_model(one: &str, other: &str) -> bool {
    let bare = |name: &str| name.strip_suffix(":latest").unwrap_or(name).to_owned();
    bare(one) == bare(other)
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
    let listed: Vec<String> = file
        .endpoints
        .iter()
        .map(|endpoint| server(&endpoint.base_url))
        .collect();
    let mut found: Vec<Listing> =
        find_local_servers(&local_candidates(&extra), transport, &cancellation)
            .await
            .into_iter()
            // A listed endpoint is asked with its own key below.
            .filter(|found| !listed.contains(&server(&found.base_url)))
            .map(|found| {
                let (models, others, cut) = sorted(found.models);
                Listing {
                    server: found.name,
                    base_url: format!("{}/v1", found.base_url),
                    api_key_env: None,
                    api_key_file: None,
                    endpoint: None,
                    protocol: Protocol::Openai,
                    models,
                    others,
                    cut,
                }
            })
            .collect();
    let mut notes = Vec::new();
    for endpoint in &file.endpoints {
        match ask(endpoint, env, transport, &cancellation).await {
            Ok(listing) => found.push(listing),
            // A server on this computer without a key was found once and written by a refresh;
            // that it does not run now is nothing to report.
            Err(_) if written_by_a_refresh(endpoint) => {}
            Err(reason) => notes.push(format!("{}: {reason}", endpoint.base_url)),
        }
    }
    (found, notes)
}

fn written_by_a_refresh(endpoint: &Endpoint) -> bool {
    endpoint.base_url.starts_with("http://127.0.0.1:")
        && endpoint.api_key_env.is_none()
        && endpoint.api_key_file.is_none()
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
        api_key_file: endpoint.api_key_file.clone(),
        protocol: endpoint.spoken().wire(),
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
    let (models, others, cut) = sorted(sendril_llm::bounded_model_ids(models));
    Ok(Listing {
        server: endpoint
            .name
            .clone()
            .unwrap_or_else(|| "endpoint".to_owned()),
        endpoint: endpoint.name.clone(),
        protocol: endpoint.spoken(),
        base_url: endpoint.url(),
        api_key_env: endpoint.api_key_env.clone(),
        api_key_file: endpoint.api_key_file.clone(),
        models,
        others,
        cut,
    })
}

/// The new text of the config file and what changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    /// The file's text.
    pub text: String,
    /// Profiles added, by name.
    pub added: Vec<String>,
    /// Profiles removed: their server answered and no longer lists their model.
    pub removed: Vec<String>,
    /// Such profiles that stay, each with why.
    pub kept: Vec<(String, &'static str)>,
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
        file.profiles
            .values()
            .any(|profile| is_for(&file, profile, base_url, model))
    };
    let mut added = Vec::new();
    let mut entries = LocalEndpoints::new(&file);
    for listing in found {
        // A server found here gets its entry even when all its models have a profile already or
        // are skipped, and the profiles a refresh wrote for it name it.
        if listing.endpoint.is_none()
            && !listing.models.is_empty()
            && let Some(endpoint) = entries.name_for(listing, &mut document)
        {
            name_endpoint(&file, listing, &endpoint, &mut document);
        }
        for model in &listing.models {
            let plain = plain_name(&listing.server, model);
            if has(&listing.base_url, model) || file.skip_models.contains(&plain) {
                continue;
            }
            let name = std::iter::once(plain.clone())
                .chain((2..).map(|number| format!("{plain}-{number}")))
                .find(|name| !names.contains(name))
                .unwrap_or(plain);
            let endpoint = match &listing.endpoint {
                Some(listed) => Some(listed.clone()),
                None => entries.name_for(listing, &mut document),
            };
            let table = profile_table(listing, endpoint.as_deref(), model);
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

    let (removed, kept) = remove_gone(&file, found, &mut document);
    let body = document.to_string();
    let text = match old {
        Some(_) => body,
        None => format!("{TEMPLATE}{body}"),
    };
    // Never leave behind a file the next run cannot read.
    ConfigFile::parse(&text, path)?;
    Ok(Merged {
        text,
        added,
        removed,
        kept,
    })
}

/// Whether `profile` is `model` on the server at `base_url`.
fn is_for(file: &ConfigFile, profile: &Settable, base_url: &str, model: &str) -> bool {
    profile
        .base_url
        .as_deref()
        .or(file.defaults.base_url.as_deref())
        .is_some_and(|url| server(url) == server(base_url))
        && profile
            .model
            .as_deref()
            .is_some_and(|own| same_model(own, model))
}

/// What a refresh calls the profile of `model`.
fn plain_name(server: &str, model: &str) -> String {
    format!("{}/{model}", slug(server))
}

/// What a refresh writes in a profile; a profile holding more has settings of the person's own.
const WRITTEN_KEYS: [&str; 6] = [
    "endpoint",
    "base_url",
    "model",
    "protocol",
    "api_key_env",
    "api_key_file",
];
/// Removes the profiles whose server answered with a model list that lacks their model, unless the
/// file uses them by name or the person gave them settings. Gives the removed and the kept.
fn remove_gone(
    file: &ConfigFile,
    found: &[Listing],
    document: &mut DocumentMut,
) -> (Vec<String>, Vec<(String, &'static str)>) {
    let mut removed = Vec::new();
    let mut kept = Vec::new();
    for (name, profile) in &file.profiles {
        let (Some(url), Some(model)) = (&profile.base_url, &profile.model) else {
            continue;
        };
        let lists: Vec<&Listing> = found
            .iter()
            .filter(|listing| server(&listing.base_url) == server(url))
            .collect();
        let gone = !lists.is_empty()
            && lists.iter().all(|listing| {
                let mut listed = listing.models.iter().chain(&listing.others).peekable();
                !listing.cut
                    && listed.peek().is_some()
                    && !listed.any(|listed| same_model(listed, model))
            });
        if !gone {
            continue;
        }
        let profiles = document.get_mut("profiles").and_then(Item::as_table_mut);
        let table = profiles.as_ref().and_then(|profiles| profiles.get(name));
        let own_settings = table
            .and_then(Item::as_table_like)
            .is_none_or(|table| table.iter().any(|(key, _)| !WRITTEN_KEYS.contains(&key)));
        let commented = table.and_then(Item::as_table).is_some_and(has_comment);
        let reason = if file.default_profile.as_ref() == Some(name) {
            Some("it is the default_profile")
        } else if file.teams.values().any(|team| {
            team.lead == *name
                || team
                    .members
                    .values()
                    .any(|profiles| profiles.names().contains(name))
        }) {
            Some("a team names it")
        } else if own_settings {
            Some("it has settings of its own")
        } else if commented {
            Some("it has a comment")
        } else {
            None
        };
        match (reason, profiles) {
            (None, Some(profiles)) => {
                profiles.remove(name);
                removed.push(name.clone());
            }
            (reason, _) => kept.push((name.clone(), reason.unwrap_or("it cannot be edited"))),
        }
    }
    (removed, kept)
}

/// Whether the person wrote a comment above or in `table`.
fn has_comment(table: &Table) -> bool {
    let above = table.decor().prefix().and_then(|prefix| prefix.as_str());
    above.is_some_and(|above| above.contains('#')) || table.to_string().contains('#')
}

/// Takes `key` out of `table` and gives the comment lines above it and the one behind it.
fn take_comments(table: &mut Table, key: &str) -> (String, String) {
    let Some((key, item)) = table.remove_entry(key) else {
        return <_>::default();
    };
    let text = |raw: Option<&toml_edit::RawString>| {
        raw.and_then(|raw| raw.as_str())
            .filter(|text| text.contains('#'))
            .unwrap_or_default()
            .to_owned()
    };
    (
        text(key.leaf_decor().prefix()),
        text(item.as_value().and_then(|value| value.decor().suffix())),
    )
}

/// Turns the profiles that repeat `listing`'s server, and have nothing of the person's own, into
/// references to its entry.
fn name_endpoint(file: &ConfigFile, listing: &Listing, endpoint: &str, document: &mut DocumentMut) {
    let Some(profiles) = document.get_mut("profiles").and_then(Item::as_table_mut) else {
        return;
    };
    for (name, profile) in &file.profiles {
        let same = profile.endpoint.is_none()
            && profile.api_key_env.is_none()
            && profile.api_key_file.is_none()
            && profile
                .protocol
                // What it takes from the top-level keys, an endpoint would replace.
                .or(file.defaults.protocol)
                .is_none_or(|spoken| spoken == listing.protocol)
            && profile
                .base_url
                .as_deref()
                .is_some_and(|url| server(url) == server(&listing.base_url));
        let Some(table) = profiles.get_mut(name).and_then(Item::as_table_mut) else {
            continue;
        };
        if !same || !table.iter().all(|(key, _)| WRITTEN_KEYS.contains(&key)) {
            continue;
        }
        let (above, behind) = take_comments(table, "base_url");
        let (above_protocol, _) = take_comments(table, "protocol");
        let model = table.remove_entry("model");
        let mut named = toml_edit::Value::from(endpoint);
        named.decor_mut().set_suffix(behind);
        let mut key = toml_edit::Key::new("endpoint");
        key.leaf_decor_mut()
            .set_prefix(format!("{above}{above_protocol}"));
        table.insert_formatted(&key, Item::Value(named));
        if let Some((key, model)) = model {
            table.insert_formatted(&key, model);
        }
    }
}

/// The `[[endpoints]]` entries a refresh writes for the servers it found itself, so that their
/// profiles name them like those of the file's own endpoints.
struct LocalEndpoints<'a> {
    file: &'a ConfigFile,
    /// The entries written now, as [`server`] and name.
    written: Vec<(String, String)>,
}

impl<'a> LocalEndpoints<'a> {
    fn new(file: &'a ConfigFile) -> Self {
        Self {
            file,
            written: Vec::new(),
        }
    }

    /// The name of the entry for `listing`'s server, written when there is none yet. `None` when
    /// the file lists the server without a name, or `endpoints` is not written as tables.
    fn name_for(&mut self, listing: &Listing, document: &mut DocumentMut) -> Option<String> {
        let url = server(&listing.base_url);
        if let Some((_, name)) = self.written.iter().find(|(written, _)| *written == url) {
            return Some(name.clone());
        }
        let listed = |endpoint: &Endpoint| server(&endpoint.base_url) == url;
        if listing.api_key_env.is_some()
            || listing.api_key_file.is_some()
            || self.file.endpoints.iter().any(listed)
        {
            return None;
        }
        let taken = |name: &String| {
            self.written.iter().any(|(_, written)| written == name)
                || self
                    .file
                    .endpoints
                    .iter()
                    .any(|endpoint| endpoint.name.as_ref() == Some(name))
        };
        let plain = slug(&listing.server);
        let name = std::iter::once(plain.clone())
            .chain((2..).map(|number| format!("{plain}-{number}")))
            .find(|name| !taken(name))
            .unwrap_or(plain);
        let mut entry = Table::new();
        entry.insert("name", value(name.as_str()));
        entry.insert("base_url", value(listing.base_url.as_str()));
        entry.insert("protocol", value(listing.protocol.name()));
        document
            .entry("endpoints")
            .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()?
            .push(entry);
        self.written.push((url, name.clone()));
        Some(name)
    }
}

/// The profile of `model`: a reference to its endpoint, or everything about the server.
fn profile_table(listing: &Listing, endpoint: Option<&str>, model: &str) -> Table {
    let mut table = Table::new();
    if let Some(endpoint) = endpoint {
        table.insert("endpoint", value(endpoint));
        table.insert("model", value(model));
        return table;
    }
    table.insert("base_url", value(listing.base_url.as_str()));
    table.insert("model", value(model));
    table.insert("protocol", value(listing.protocol.name()));
    if let Some(variable) = &listing.api_key_env {
        table.insert("api_key_env", value(variable.as_str()));
    }
    if let Some(path) = &listing.api_key_file {
        table.insert("api_key_file", value(path.to_string_lossy().as_ref()));
    }
    table
}

/// A server's name as part of a profile name.
fn slug(server: &str) -> String {
    server
        .split_whitespace()
        .next()
        .unwrap_or("endpoint")
        .to_ascii_lowercase()
}

/// Writes `text` beside the file and renames it, so a failed write leaves the old file. A link
/// stays one, and the file stays as private as it was.
fn write(path: &Path, text: &str) -> Result<(), ConfigError> {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    write_as(&real, text, &real)
}

/// Keeps `old`, the text of the file at `path`, in `config.toml.bak`.
fn back_up(path: &Path, old: &str) -> Result<(), ConfigError> {
    write_as(&path.with_extension("toml.bak"), old, path)
}

/// Writes `text` to `path` with the permissions of `like`, if that exists.
fn write_as(path: &Path, text: &str, like: &Path) -> Result<(), ConfigError> {
    let unwritable = |error: std::io::Error| ConfigError::Unwritable {
        path: path.display().to_string(),
        message: error.to_string(),
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(unwritable)?;
    }
    // Made anew, so that it is neither a link nor a file of somebody else.
    let partial = path.with_extension(format!("toml.new-{}", std::process::id()));
    let permissions = std::fs::metadata(like).map(|found| found.permissions());
    std::fs::File::create_new(&partial)
        .and_then(|mut file| {
            if let Ok(permissions) = permissions {
                file.set_permissions(permissions)?;
            }
            std::io::Write::write_all(&mut file, text.as_bytes())
        })
        .map_err(unwritable)?;
    std::fs::rename(&partial, path).map_err(unwritable)
}

/// What a refresh found and said.
#[derive(Debug)]
pub struct Refreshed {
    /// What happened, for the person.
    pub lines: Vec<String>,
    /// What the servers listed.
    pub found: Vec<Listing>,
}

/// The models to tick: the profiles of the file, which are on, and the skipped ones, which are off.
fn wanted(file: &ConfigFile) -> (Vec<String>, Vec<bool>) {
    let mut names: BTreeMap<&str, bool> = file
        .skip_models
        .iter()
        .map(|name| (name.as_str(), false))
        .collect();
    names.extend(file.profiles.keys().map(|name| (name.as_str(), true)));
    names
        .into_iter()
        .map(|(name, on)| (name.to_owned(), on))
        .unzip()
}

/// The server and the model of `profile`, and the name a refresh would give it; `None` when neither
/// what was `found` nor the file's endpoints say what its server is called.
fn listed_as(
    file: &ConfigFile,
    profile: &Settable,
    found: &[Listing],
) -> Option<(String, String, String)> {
    let url = profile
        .base_url
        .as_ref()
        .or(file.defaults.base_url.as_ref())?;
    let own = profile.model.as_ref()?;
    let listing = found
        .iter()
        .find(|listing| server(&listing.base_url) == server(url));
    let model = listing
        .and_then(|listing| listing.models.iter().find(|model| same_model(model, own)))
        .unwrap_or(own);
    let called = match listing {
        Some(listing) => &listing.server,
        None => file
            .endpoints
            .iter()
            .find(|endpoint| server(&endpoint.base_url) == server(url))?
            .name
            .as_ref()?,
    };
    Some((url.clone(), model.clone(), plain_name(called, model)))
}

/// The text of the file with only the ticked models: the others lose their profile and are
/// skipped from now on; a ticked one that was skipped is added again from `found`.
fn select(
    old: &str,
    names: &[String],
    ticked: &[bool],
    found: &[Listing],
    path: &Path,
) -> Result<String, ConfigError> {
    let file = ConfigFile::parse(old, path)?;
    let mut document = document(old, path)?;
    let mut skipped: Vec<String> = Vec::new();
    let dropped = |name: &String| names.iter().zip(ticked).any(|(n, on)| n == name && !on);
    for name in names.iter().filter(|name| dropped(name)) {
        // Skipped by the name a refresh would give the model, not the person's own for it.
        let model = file
            .profiles
            .get(name)
            .and_then(|profile| listed_as(&file, profile, found));
        let skip = match model {
            // Another profile of this model stays, so no refresh adds one.
            Some((url, model, _))
                if file.profiles.iter().any(|(other, profile)| {
                    !dropped(other) && is_for(&file, profile, &url, &model)
                }) =>
            {
                None
            }
            Some((_, _, plain)) => Some(plain),
            None => Some(name.clone()),
        };
        if let Some(skip) = skip.filter(|skip| !skipped.contains(skip)) {
            skipped.push(skip);
        }
        if let Some(profiles) = document.get_mut("profiles").and_then(Item::as_table_mut) {
            profiles.remove(name);
        }
        if document.get("default_profile").and_then(Item::as_str) == Some(name) {
            document.remove("default_profile");
        }
    }
    if skipped.is_empty() {
        document.remove("skip_models");
    } else {
        document["skip_models"] = value(Array::from_iter(skipped));
    }
    Ok(merge(Some(&document.to_string()), found, path)?.text)
}

/// Lets the person tick the models they want and pick the default, on a terminal. Escape leaves
/// the file as it is. A file that loses profiles is first copied to `config.toml.bak`.
pub fn choose(path: &Path, found: &[Listing], term: &Term) -> Result<(), ConfigError> {
    let gone = |error: std::io::Error| ConfigError::Unwritable {
        path: "the terminal".to_owned(),
        message: error.to_string(),
    };
    let file = ConfigFile::load(path)?;
    let (names, ticked) = wanted(&file);
    if names.len() < 2 {
        return Ok(());
    }
    let mut models = Menu::many(names.clone(), ticked.clone());
    let title = "Models (up/down, space ticks, a all, Enter saves, Esc keeps them as they are):";
    if models.show(term, title).map_err(gone)? && models.ticked() != ticked {
        let old = read(path)?;
        let text = select(&old, &names, models.ticked(), found, path)?;
        back_up(path, &old)?;
        write(path, &text)?;
        term.write_line(&format!(
            "saved; the file as it was is in {}",
            path.with_extension("toml.bak").display()
        ))
        .map_err(gone)?;
    }
    let file = ConfigFile::load(path)?;
    let names: Vec<String> = file.profiles.keys().cloned().collect();
    if names.is_empty() {
        return Ok(());
    }
    let current = names
        .iter()
        .position(|name| file.default_profile.as_ref() == Some(name));
    let mut default = Menu::one(names.clone(), current.unwrap_or(0));
    let title = "Default profile (up/down, Enter, Esc keeps it):";
    if default.show(term, title).map_err(gone)? {
        let name = &names[default.cursor()];
        if current != Some(default.cursor()) {
            let mut document = document(&read(path)?, path)?;
            document["default_profile"] = value(name.as_str());
            write(path, &document.to_string())?;
        }
        term.write_line(&format!("default_profile = {name:?}"))
            .map_err(gone)?;
    }
    Ok(())
}

fn read(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path).map_err(|error| ConfigError::Unreadable {
        path: path.display().to_string(),
        message: error.to_string(),
    })
}

fn document(text: &str, path: &Path) -> Result<DocumentMut, ConfigError> {
    text.parse()
        .map_err(|error: toml_edit::TomlError| ConfigError::Invalid {
            path: path.display().to_string(),
            message: error.to_string(),
        })
}

/// Discovers and writes the file at `path`; the lines say what happened.
pub async fn refresh(
    path: &Path,
    env: &dyn Environment,
    transport: &dyn LlmProbeTransport,
) -> Result<Refreshed, ConfigError> {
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
            .removed
            .iter()
            .map(|name| format!("removed profile {name}: its server no longer lists the model")),
    );
    lines.extend(merged.kept.iter().map(|(name, reason)| {
        format!("profile {name}: its server no longer lists the model; kept, as {reason}")
    }));
    if old.as_deref() == Some(merged.text.as_str()) {
        lines.push(format!("{} is up to date", path.display()));
        return Ok(Refreshed { lines, found });
    }
    if let Some(old) = old.as_deref().filter(|_| !merged.removed.is_empty()) {
        back_up(path, old)?;
        let kept = path.with_extension("toml.bak");
        lines.push(format!("the file as it was is in {}", kept.display()));
    }
    write(path, &merged.text)?;
    lines.push(format!("wrote {}", path.display()));
    Ok(Refreshed { lines, found })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(models: &[&str]) -> Listing {
        Listing {
            server: "oMLX".into(),
            base_url: "http://127.0.0.1:8001/v1".into(),
            api_key_env: None,
            api_key_file: None,
            endpoint: None,
            protocol: Protocol::Openai,
            models: models.iter().map(|model| (*model).to_owned()).collect(),
            others: Vec::new(),
            cut: false,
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
        assert_eq!(merged.removed, ["old"]);
        assert!(!file.profiles.contains_key("old"));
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

    #[test]
    fn a_key_file_is_written_as_named_not_the_key() {
        let found = [Listing {
            server: "spark".into(),
            base_url: "http://127.0.0.1:1/v1".into(),
            api_key_env: None,
            api_key_file: Some("~/.config/spark/key".into()),
            endpoint: None,
            protocol: Protocol::Openai,
            models: vec!["m".into()],
            others: Vec::new(),
            cut: false,
        }];
        let merged = merge(None, &found, Path::new("config.toml")).expect("merged");
        assert!(
            merged
                .text
                .contains("api_key_file = \"~/.config/spark/key\""),
            "{}",
            merged.text
        );
    }

    #[test]
    fn a_named_endpoint_of_the_file_gives_profiles_that_refer_to_it() {
        let old = "[[endpoints]]\nname = \"spark\"\nbase_url = \"http://spark:8000/v1\"\n";
        let mut found = listing(&["glm"]);
        found.server = "spark".into();
        found.base_url = "http://spark:8000/v1".into();
        found.endpoint = Some("spark".into());
        let merged = merge(Some(old), &[found.clone()], Path::new("c.toml")).expect("merged");
        assert!(
            merged
                .text
                .contains("endpoint = \"spark\"\nmodel = \"glm\""),
            "{}",
            merged.text
        );
        assert_eq!(
            merged.text.matches("base_url").count(),
            1,
            "{}",
            merged.text
        );
        let again = merge(Some(&merged.text), &[found], Path::new("c.toml")).expect("merged");
        assert!(again.added.is_empty(), "{}", again.text);
    }

    #[test]
    fn a_found_server_gets_an_endpoint_that_its_profiles_name() {
        let merged = merge(None, &[listing(&["a", "b"])], Path::new("c.toml")).expect("merged");
        let file = parsed(&merged.text);
        assert_eq!(file.endpoints.len(), 1, "{}", merged.text);
        assert_eq!(file.endpoints[0].name.as_deref(), Some("omlx"));
        for name in ["omlx/a", "omlx/b"] {
            assert_eq!(file.profiles[name].endpoint.as_deref(), Some("omlx"));
        }
        // The next refresh asks it as a listed endpoint; a new model joins the same entry.
        let mut again = listing(&["a", "b", "c"]);
        again.endpoint = Some("omlx".into());
        let next = merge(Some(&merged.text), &[again], Path::new("c.toml")).expect("merged");
        assert_eq!(next.added, ["omlx/c"]);
        assert_eq!(parsed(&next.text).endpoints.len(), 1, "{}", next.text);
    }

    #[test]
    fn a_found_server_gets_an_endpoint_even_when_it_adds_no_profile() {
        let old = "skip_models = [\"omlx/b\"]\n\n# mine\n[profiles.\"omlx/a\"]\nbase_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"a\"\nprotocol = \"openai\"\n";
        let merged =
            merge(Some(old), &[listing(&["a", "b"])], Path::new("c.toml")).expect("merged");
        assert!(merged.added.is_empty(), "{}", merged.text);
        let file = parsed(&merged.text);
        assert_eq!(
            file.endpoints[0].name.as_deref(),
            Some("omlx"),
            "{}",
            merged.text
        );
        assert!(
            merged
                .text
                .contains("# mine\n[profiles.\"omlx/a\"]\nendpoint = \"omlx\"\nmodel = \"a\"\n"),
            "{}",
            merged.text
        );
        assert_eq!(
            merged.text.matches("base_url").count(),
            1,
            "{}",
            merged.text
        );
    }

    #[test]
    fn a_found_server_does_not_take_the_name_of_another_endpoint() {
        let old = "[[endpoints]]\nname = \"omlx\"\nbase_url = \"http://elsewhere:8000/v1\"\n";
        let merged = merge(Some(old), &[listing(&["a"])], Path::new("c.toml")).expect("merged");
        let profile = &parsed(&merged.text).profiles["omlx/a"];
        assert_eq!(
            profile.endpoint.as_deref(),
            Some("omlx-2"),
            "{}",
            merged.text
        );
    }

    #[test]
    fn a_gone_model_the_file_relies_on_keeps_its_profile() {
        let old = "default_profile = \"main\"\n\
                   [profiles.main]\nbase_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"x\"\n\
                   [profiles.tuned]\nbase_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"y\"\n\
                   native_tools = true\n\
                   [profiles.led]\nbase_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"z\"\n\
                   [teams.t]\nlead = \"led\"\n\
                   [profiles.away]\nbase_url = \"http://elsewhere:1/v1\"\nmodel = \"q\"\n";
        let merged = merge(Some(old), &[listing(&["a"])], Path::new("c.toml")).expect("merged");
        assert!(merged.removed.is_empty(), "{}", merged.text);
        let kept: Vec<&str> = merged.kept.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(kept, ["led", "main", "tuned"]);
    }

    #[test]
    fn a_profile_goes_only_when_its_model_is_certainly_gone() {
        let profile = |model: &str| {
            format!("[profiles.p]\nbase_url = \"http://localhost:8001/v1\"\nmodel = \"{model}\"\n")
        };
        let merged = |model: &str, found: &Listing| {
            merge(
                Some(&profile(model)),
                std::slice::from_ref(found),
                Path::new("c.toml"),
            )
            .expect("merged")
        };
        let latest = merged("llama3.2", &listing(&["llama3.2:latest"]));
        assert!(latest.removed.is_empty() && latest.added.is_empty());
        let mut speech = listing(&["a"]);
        speech.others.push("my-tts".into());
        assert!(merged("my-tts", &speech).removed.is_empty());
        let mut cut = listing(&["a"]);
        cut.cut = true;
        assert!(merged("z", &cut).removed.is_empty());
        assert_eq!(merged("z", &listing(&["a"])).removed, ["p"]);
    }

    #[test]
    fn comments_survive_a_refresh() {
        let old = "[profiles.a]\n# the big one\nbase_url = \"http://127.0.0.1:8001/v1\" # desk\n\
                   # slow\nmodel = \"a\"\n\n# keep me\n[profiles.z]\n\
                   base_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"z\"\n";
        let merged = merge(Some(old), &[listing(&["a"])], Path::new("c.toml")).expect("merged");
        assert!(merged.removed.is_empty(), "{}", merged.text);
        assert!(
            merged
                .text
                .contains("# the big one\nendpoint = \"omlx\" # desk\n# slow\nmodel = \"a\""),
            "{}",
            merged.text
        );
        assert!(merged.text.contains("# keep me"), "{}", merged.text);
    }

    #[test]
    fn a_profile_that_inherits_another_protocol_is_not_moved_to_the_endpoint() {
        let old = "protocol = \"responses\"\n[profiles.a]\n\
                   base_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"a\"\n";
        let merged = merge(Some(old), &[listing(&["a"])], Path::new("c.toml")).expect("merged");
        assert_eq!(parsed(&merged.text).profiles["a"].endpoint, None);
    }

    #[test]
    fn a_refresh_leaves_tool_calls_to_the_protocol() {
        let merged = merge(None, &[], Path::new("c.toml")).expect("merged");
        assert_eq!(parsed(&merged.text).defaults.native_tools, None);
    }

    #[test]
    fn unticking_a_profile_with_a_name_of_its_own_skips_the_model() {
        let path = Path::new("c.toml");
        let found = [listing(&["a", "b"])];
        let old = "[profiles.fast]\nbase_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"a\"\n\
                   [profiles.twin]\nbase_url = \"http://127.0.0.1:8001/v1\"\nmodel = \"a\"\n";
        let names = ["fast".to_owned(), "twin".to_owned()];
        let none = parsed(&select(old, &names, &[false, false], &found, path).expect("selected"));
        assert_eq!(none.skip_models, ["omlx/a"]);
        assert_eq!(none.profiles.keys().collect::<Vec<_>>(), ["omlx/b"]);
        let one = parsed(&select(old, &names, &[false, true], &found, path).expect("selected"));
        assert!(one.skip_models.is_empty());
        assert_eq!(one.profiles.keys().collect::<Vec<_>>(), ["omlx/b", "twin"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_private_file_stays_linked_and_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = tempfile::tempdir().expect("tempdir");
        let (real, link) = (folder.path().join("dot.toml"), folder.path().join("c.toml"));
        std::fs::write(&real, "old").expect("file");
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).expect("mode");
        std::os::unix::fs::symlink(&real, &link).expect("link");
        back_up(&link, "old").expect("kept");
        write(&link, "new").expect("written");
        assert!(std::fs::symlink_metadata(&link).expect("link").is_symlink());
        assert_eq!(std::fs::read_to_string(&real).expect("text"), "new");
        for file in [real, link.with_extension("toml.bak")] {
            let mode = std::fs::metadata(&file).expect("file").permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", file.display());
        }
    }

    #[test]
    fn unticked_models_lose_their_profile_and_stay_out_until_ticked_again() {
        let path = Path::new("c.toml");
        let found = [listing(&["a", "b"])];
        let first = merge(None, &found, path).expect("merged").text;
        let (names, ticked) = wanted(&parsed(&first));
        assert_eq!(names, ["omlx/a", "omlx/b"]);
        assert_eq!(ticked, [true, true]);

        let without = select(&first, &names, &[false, true], &found, path).expect("selected");
        let file = parsed(&without);
        assert!(!file.profiles.contains_key("omlx/a"), "{without}");
        assert_eq!(file.skip_models, ["omlx/a"]);
        assert_eq!(file.default_profile, None, "{without}");
        let next = merge(Some(&without), &found, path).expect("merged");
        assert!(next.added.is_empty(), "{}", next.text);
        assert_eq!(wanted(&parsed(&next.text)).1, [false, true]);

        let again = select(&next.text, &names, &[true, true], &found, path).expect("selected");
        let file = parsed(&again);
        assert!(file.profiles.contains_key("omlx/a"), "{again}");
        assert!(file.skip_models.is_empty(), "{again}");
    }
}
