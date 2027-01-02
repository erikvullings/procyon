//! Where a run's settings come from: flags, the environment, a profile and the config file, in
//! that order. The file holds the *name* of the variable with the key, never the key.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sendril_agent::{Permission, PermissionRule, glob_matches};
use sendril_llm::WireProtocol;
use serde::Deserialize;

use crate::error::ConfigError;

/// The environment variables `sendril` reads.
pub mod vars {
    /// Overrides the config file's location.
    pub const CONFIG: &str = "SENDRIL_CONFIG";
    /// The endpoint's base URL.
    pub const BASE_URL: &str = "SENDRIL_BASE_URL";
    /// The model.
    pub const MODEL: &str = "SENDRIL_MODEL";
    /// The name of the variable that holds the API key.
    pub const API_KEY_ENV: &str = "SENDRIL_API_KEY_ENV";
    /// `true` or `false`: native tool calls.
    pub const NATIVE_TOOLS: &str = "SENDRIL_NATIVE_TOOLS";
    /// The model's context window, in tokens.
    pub const CONTEXT_WINDOW: &str = "SENDRIL_CONTEXT_WINDOW";
    /// The wire protocol of the endpoint.
    pub const PROTOCOL: &str = "SENDRIL_PROTOCOL";
    /// The SearXNG instance `web_search` asks.
    pub const SEARCH_URL: &str = "SENDRIL_SEARCH_URL";
}

/// The smallest context window accepted: below this not even the instructions fit.
pub const MIN_CONTEXT_WINDOW: u64 = 1024;

/// The wire protocol of an endpoint, as `--protocol` and the config file name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// OpenAI-compatible chat completions.
    Openai,
    /// OpenAI Responses.
    Responses,
    /// Anthropic Messages.
    Anthropic,
    /// Google Gemini.
    Gemini,
    /// Ollama's native chat.
    Ollama,
}

impl Protocol {
    /// As the config file writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Responses => "responses",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
        }
    }

    /// The protocol of `sendril-llm` this stands for.
    pub fn wire(self) -> WireProtocol {
        match self {
            Self::Openai => WireProtocol::OpenAiChat,
            Self::Responses => WireProtocol::OpenAiResponses,
            Self::Anthropic => WireProtocol::AnthropicMessages,
            Self::Gemini => WireProtocol::Gemini,
            Self::Ollama => WireProtocol::Ollama,
        }
    }
}

/// Settings a table of the config file may hold.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    /// The name of an `[[endpoints]]` entry that gives the URL, the protocol and the key.
    pub endpoint: Option<String>,
    /// The endpoint's base URL.
    pub base_url: Option<String>,
    /// The model.
    pub model: Option<String>,
    /// The variable that holds the key.
    pub api_key_env: Option<String>,
    /// A file that holds the key, in place of a variable: absolute, or starting with `~/`.
    pub api_key_file: Option<PathBuf>,
    /// The endpoint's wire protocol.
    pub protocol: Option<Protocol>,
    /// Native tool calls instead of the text protocol.
    pub native_tools: Option<bool>,
    /// Seconds the whole run may take.
    pub timeout: Option<u64>,
    /// Most model calls with tool calls.
    pub max_steps: Option<usize>,
    /// The model's context window in tokens; history is compacted to stay inside it.
    pub context_window: Option<u64>,
    /// The SearXNG instance `web_search` asks.
    pub search_url: Option<String>,
    /// The MCP server list; a relative path is taken from the config file's folder.
    pub mcp: Option<PathBuf>,
    /// `--allow-edits`.
    pub allow_edits: Option<bool>,
    /// `--allow-exec`.
    pub allow_exec: Option<bool>,
    /// `--unsandboxed`.
    pub unsandboxed: Option<bool>,
    /// `--allow-secrets`.
    pub allow_secrets: Option<bool>,
    /// `--web`.
    pub web: Option<bool>,
    /// `--sub-agents`.
    pub sub_agents: Option<bool>,
    /// `--worktrees`.
    pub worktrees: Option<bool>,
    /// `--auto-approve`.
    pub auto_approve: Option<bool>,
    /// `--plan`.
    pub plan: Option<bool>,
    /// `--vision`.
    pub vision: Option<bool>,
    /// Whether the prompt lists the skills by name (the default); without, the model searches them.
    pub skill_list: Option<bool>,
    /// Whether speeds and times are shown (the default).
    pub timing: Option<bool>,
    /// `[[permissions]]`: rules for single calls.
    #[serde(default)]
    pub permissions: Vec<Rule>,
}

/// One `[[permissions]]` table. A table of its own, so that a misspelt `pattern` is an error
/// rather than a rule for every call of the tool.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// The tool names the rule covers (`exec`, `edit_file`, `github__*`, `*`).
    pub tool: String,
    /// The paths, command lines or URLs it covers; without one, every call of the tool.
    pub pattern: Option<String>,
    /// `allow`, `ask` or `deny`.
    pub permission: Permission,
}

impl Rule {
    fn harness(&self) -> PermissionRule {
        PermissionRule {
            tool: self.tool.clone(),
            pattern: self.pattern.clone(),
            permission: self.permission,
        }
    }
}

/// The profiles one member of a team may run on: one, or any free one of several.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Profiles {
    /// `member = "profile"`.
    One(String),
    /// `member = ["a", "b"]`.
    Any(Vec<String>),
}

impl Profiles {
    /// The profile names, in the order written.
    pub fn names(&self) -> &[String] {
        match self {
            Self::One(name) => std::slice::from_ref(name),
            Self::Any(names) => names,
        }
    }
}

/// A `[teams.NAME]` table: the profile of the leader and those of the members.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeamTable {
    /// The profile of the coordinator.
    pub lead: String,
    /// `[teams.NAME.members]`: an agent or built-in role, and where it runs.
    #[serde(default)]
    pub members: BTreeMap<String, Profiles>,
}

/// An extra endpoint `config refresh` asks for its models.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    /// The base URL, with or without `/v1`.
    pub base_url: String,
    /// The variable that holds its key, when it asks for one.
    pub api_key_env: Option<String>,
    /// A file that holds the key, in place of a variable: absolute, or starting with `~/`.
    pub api_key_file: Option<PathBuf>,
    /// What its profiles are named after (`name/model`), to tell machines apart.
    pub name: Option<String>,
    /// The machine it runs on, when its address does not say: `calls_per_machine` counts by it.
    pub machine: Option<String>,
    /// Model calls at once on that machine, in place of the top-level `calls_per_machine`.
    pub calls_per_machine: Option<usize>,
    /// Its wire protocol; without it, guessed from the address.
    pub protocol: Option<Protocol>,
}

/// `config.toml`: the top-level keys are the defaults, `[profiles.NAME]` tables override them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigFile {
    /// The profile used when `--profile` is not given.
    pub default_profile: Option<String>,
    /// Named tables.
    pub profiles: BTreeMap<String, Table>,
    /// `[[endpoints]]`: servers to ask besides the known ones.
    pub endpoints: Vec<Endpoint>,
    /// `skip_models`: profile names the person does not want; a refresh does not add them.
    pub skip_models: Vec<String>,
    /// `[teams.NAME]` tables.
    pub teams: BTreeMap<String, TeamTable>,
    /// The team used when `--team` is not given.
    pub team: Option<String>,
    /// Most calls of a team at once per machine.
    pub calls_per_machine: Option<usize>,
    /// The top-level settings.
    pub defaults: Table,
}

impl ConfigFile {
    /// Parses the text of a config file; `path` names it in errors.
    pub fn parse(text: &str, path: &Path) -> Result<Self, ConfigError> {
        let invalid = |error: toml::de::Error| ConfigError::Invalid {
            path: path.display().to_string(),
            message: error.message().to_owned(),
        };
        let mut table: toml::Table = toml::from_str(text).map_err(invalid)?;
        let mut file = Self::default();
        if let Some(value) = table.remove("default_profile") {
            file.default_profile = Some(value.try_into().map_err(invalid)?);
        }
        if let Some(value) = table.remove("profiles") {
            file.profiles = value.try_into().map_err(invalid)?;
        }
        if let Some(value) = table.remove("endpoints") {
            file.endpoints = value.try_into().map_err(invalid)?;
        }
        if let Some(value) = table.remove("skip_models") {
            file.skip_models = value.try_into().map_err(invalid)?;
        }
        if let Some(value) = table.remove("teams") {
            file.teams = value.try_into().map_err(invalid)?;
        }
        if let Some(value) = table.remove("team") {
            file.team = Some(value.try_into().map_err(invalid)?);
        }
        if let Some(value) = table.remove("calls_per_machine") {
            file.calls_per_machine = Some(value.try_into().map_err(invalid)?);
        }
        file.defaults = toml::Value::Table(table).try_into().map_err(invalid)?;
        file.follow_endpoints()
            .map_err(|message| ConfigError::Invalid {
                path: path.display().to_string(),
                message,
            })?;
        Ok(file)
    }

    /// Gives every table that names an endpoint what that endpoint says.
    fn follow_endpoints(&mut self) -> Result<(), String> {
        self.defaults.follow(&self.endpoints)?;
        for (name, profile) in &mut self.profiles {
            profile
                .follow(&self.endpoints)
                .map_err(|reason| format!("profile {name}: {reason}"))?;
        }
        Ok(())
    }

    /// Reads the file at `path`; a file that does not exist is an empty configuration.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text, path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(ConfigError::Unreadable {
                path: path.display().to_string(),
                message: error.to_string(),
            }),
        }
    }
}

impl Table {
    /// Fills in the URL, the protocol and the key from the endpoint it names. Its own protocol and
    /// key win; its own URL is refused, so that an endpoint's key is never sent elsewhere.
    fn follow(&mut self, endpoints: &[Endpoint]) -> Result<(), String> {
        let Some(wanted) = &self.endpoint else {
            return Ok(());
        };
        let mut named = endpoints
            .iter()
            .filter(|endpoint| endpoint.name.as_ref() == Some(wanted));
        let endpoint = named
            .next()
            .ok_or_else(|| format!("there is no [[endpoints]] entry named {wanted:?}"))?;
        if named.next().is_some() {
            return Err(format!("two [[endpoints]] entries are named {wanted:?}"));
        }
        if self.base_url.is_some() {
            return Err("give `endpoint` or `base_url`, not both".to_owned());
        }
        self.base_url = Some(endpoint.url());
        self.protocol = self.protocol.or(Some(endpoint.spoken()));
        if self.api_key_env.is_none() && self.api_key_file.is_none() {
            self.api_key_env.clone_from(&endpoint.api_key_env);
            self.api_key_file.clone_from(&endpoint.api_key_file);
        }
        Ok(())
    }
}

/// Where a key is: a variable or a file.
type KeySource<'a> = (&'a Option<String>, &'a Option<PathBuf>);

const NO_KEY: KeySource<'static> = (&None, &None);

fn has_key((variable, file): KeySource<'_>) -> bool {
    variable.is_some() || file.is_some()
}

impl Table {
    fn key(&self) -> KeySource<'_> {
        (&self.api_key_env, &self.api_key_file)
    }

    /// Whether what the table says of its server holds for the one at `base_url`: it is that
    /// server, or the table names none.
    fn describes(&self, base_url: &str) -> bool {
        self.base_url
            .as_deref()
            .is_none_or(|own| root(own) == root(base_url))
    }
}

impl ConfigFile {
    /// Every variable and every file the config names that holds a key, in use or not: commands
    /// get none of them.
    pub fn keys(&self) -> (Vec<String>, Vec<PathBuf>) {
        let tables = std::iter::once(&self.defaults).chain(self.profiles.values());
        let sources: Vec<KeySource<'_>> = tables
            .map(Table::key)
            .chain(
                self.endpoints
                    .iter()
                    .map(|endpoint| (&endpoint.api_key_env, &endpoint.api_key_file)),
            )
            .collect();
        (
            sources
                .iter()
                .filter_map(|(variable, _)| (*variable).clone())
                .collect(),
            sources
                .iter()
                .filter_map(|(_, file)| (*file).clone())
                .collect(),
        )
    }
}

impl Endpoint {
    /// Its base URL as a profile gives it: ending in `/v1`.
    pub fn url(&self) -> String {
        format!("{}/v1", root(&self.base_url))
    }

    /// The protocol it names, else the one its address suggests.
    pub fn spoken(&self) -> Protocol {
        self.protocol.unwrap_or_else(|| {
            match WireProtocol::detect(&self.base_url).unwrap_or_default() {
                WireProtocol::AnthropicMessages => Protocol::Anthropic,
                WireProtocol::Gemini => Protocol::Gemini,
                WireProtocol::OpenAiResponses => Protocol::Responses,
                WireProtocol::Ollama => Protocol::Ollama,
                WireProtocol::OpenAiChat => Protocol::Openai,
            }
        })
    }
}

/// `url` without a trailing `/` or `/v1`, to tell two spellings of one endpoint apart.
pub fn root(url: &str) -> &str {
    let url = url.trim_end_matches('/');
    url.strip_suffix("/v1").unwrap_or(url)
}

/// What the flags of one run say about the model; `None` leaves the choice to the other sources.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelFlags {
    /// `--base-url`.
    pub base_url: Option<String>,
    /// `--model`.
    pub model: Option<String>,
    /// `--api-key-env`.
    pub api_key_env: Option<String>,
    /// `--protocol`.
    pub protocol: Option<Protocol>,
    /// `--native-tools` (`Some(true)`) or `--text-tools` (`Some(false)`).
    pub native_tools: Option<bool>,
    /// `--timeout`, in seconds.
    pub timeout: Option<u64>,
    /// `--profile`.
    pub profile: Option<String>,
    /// `--team`.
    pub team: Option<String>,
    /// `--context-window`, in tokens.
    pub context_window: Option<u64>,
    /// `--search-url`.
    pub search_url: Option<String>,
    /// `--max-steps`.
    pub max_steps: Option<usize>,
    /// `--mcp`.
    pub mcp: Option<PathBuf>,
    /// The yes-or-no flags; `None` leaves the choice to the config file.
    pub permissions: Choices,
}

/// The yes-or-no settings as far as a source names them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Choices {
    /// `--allow-edits` or `--no-allow-edits`.
    pub allow_edits: Option<bool>,
    /// `--allow-exec` or `--no-allow-exec`.
    pub allow_exec: Option<bool>,
    /// `--unsandboxed` or `--no-unsandboxed`.
    pub unsandboxed: Option<bool>,
    /// `--allow-secrets` or `--no-allow-secrets`.
    pub allow_secrets: Option<bool>,
    /// `--web` or `--no-web`.
    pub web: Option<bool>,
    /// `--sub-agents` or `--no-sub-agents`.
    pub sub_agents: Option<bool>,
    /// `--worktrees` or `--no-worktrees`.
    pub worktrees: Option<bool>,
    /// `--auto-approve` or `--no-auto-approve`.
    pub auto_approve: Option<bool>,
    /// `--plan` or `--no-plan`.
    pub plan: Option<bool>,
    /// `--vision` or `--no-vision`.
    pub vision: Option<bool>,
}

/// What a run may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Permissions {
    /// Change files.
    pub allow_edits: bool,
    /// Run commands.
    pub allow_exec: bool,
    /// Run them outside the sandbox.
    pub unsandboxed: bool,
    /// Commands may read secret files.
    pub allow_secrets: bool,
    /// Read the web.
    pub web: bool,
    /// Hand research to sub-agents.
    pub sub_agents: bool,
    /// Whether a sub-agent that writes gets a git worktree of its own.
    pub worktrees: bool,
    /// Answer every question with yes.
    pub auto_approve: bool,
    /// Plan first.
    pub plan: bool,
}

/// The resolved settings of a run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// The endpoint's base URL, as given.
    pub base_url: String,
    /// The model.
    pub model: String,
    /// The variable that holds the key, when there is one.
    pub api_key_env: Option<String>,
    /// A file that holds the key, in place of a variable: absolute, or starting with `~/`.
    pub api_key_file: Option<PathBuf>,
    /// The file has a key, but for another server than the one the flags or the environment name.
    pub key_withheld: bool,
    /// The endpoint's wire protocol.
    pub protocol: WireProtocol,
    /// The team of this run.
    pub team: Option<String>,
    /// The model can look at images.
    pub vision: bool,
    /// Native tool calls instead of the text protocol.
    pub native_tools: bool,
    /// How long the whole run may take; `None` is no limit.
    pub timeout: Option<Duration>,
    /// The context window in tokens when the person gave one; `None` asks the endpoint (see
    /// `window`).
    pub context_window: Option<u64>,
    /// The SearXNG instance `web_search` asks.
    pub search_url: Option<String>,
    /// The permission rules of the file: the top-level ones, then the profile's.
    pub rules: Vec<PermissionRule>,
    /// Whether the prompt lists the skills; `None` is yes.
    pub skill_list: Option<bool>,
    /// Whether speeds and times are shown (the default).
    pub timing: Option<bool>,
    /// Most model calls with tool calls.
    pub max_steps: Option<usize>,
    /// The MCP server list.
    pub mcp: Option<PathBuf>,
    /// What the run may do.
    pub permissions: Permissions,
    /// The permissions that are on because the config file says so, by flag name.
    pub from_file: Vec<&'static str>,
}

/// Where the environment is read from: `std::env::var` in the program, a map in tests.
pub trait Environment {
    /// The variable's value when it is set and not empty.
    fn get(&self, name: &str) -> Option<String>;
}

/// The process environment.
pub struct ProcessEnv;

impl Environment for ProcessEnv {
    fn get(&self, name: &str) -> Option<String> {
        std::env::var(name)
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    }
}

/// The first of the options that is set.
fn first<T>(options: impl IntoIterator<Item = Option<T>>) -> Option<T> {
    options.into_iter().flatten().next()
}

/// Reads `SENDRIL_NATIVE_TOOLS`.
fn env_bool(env: &dyn Environment) -> Result<Option<bool>, ConfigError> {
    let Some(value) = env.get(vars::NATIVE_TOOLS) else {
        return Ok(None);
    };
    match value.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(Some(true)),
        "0" | "false" | "no" | "off" => Ok(Some(false)),
        _ => Err(ConfigError::BadBool {
            name: vars::NATIVE_TOOLS,
            value,
        }),
    }
}

/// Reads `SENDRIL_PROTOCOL`.
fn env_protocol(env: &dyn Environment) -> Result<Option<Protocol>, ConfigError> {
    env.get(vars::PROTOCOL)
        .map(|value| {
            <Protocol as clap::ValueEnum>::from_str(&value, true).map_err(|_| {
                ConfigError::BadProtocol {
                    name: vars::PROTOCOL,
                    value,
                }
            })
        })
        .transpose()
}

/// Reads `SENDRIL_CONTEXT_WINDOW`.
fn env_window(env: &dyn Environment) -> Result<Option<u64>, ConfigError> {
    env.get(vars::CONTEXT_WINDOW)
        .map(|value| {
            value
                .replace('_', "")
                .parse()
                .map_err(|_| ConfigError::BadNumber {
                    name: vars::CONTEXT_WINDOW,
                    value,
                })
        })
        .transpose()
}

/// The `[teams.NAME]` table called `name`.
pub fn team_table<'a>(file: &'a ConfigFile, name: &str) -> Result<&'a TeamTable, ConfigError> {
    file.teams
        .get(name)
        .ok_or_else(|| ConfigError::UnknownTeam {
            name: name.to_owned(),
            known: file.teams.keys().cloned().collect::<Vec<_>>().join(", "),
        })
}

/// The profiles a team's `name` stands for: itself, or with `*` every profile it matches, so that
/// a team keeps working when a server changes its model. Empty when a pattern matches none.
pub fn team_profiles(file: &ConfigFile, name: &str) -> Vec<String> {
    if !name.contains('*') {
        return vec![name.to_owned()];
    }
    file.profiles
        .keys()
        .filter(|profile| glob_matches(name, profile))
        .cloned()
        .collect()
}

/// The one profile the leader of `team` runs on.
pub fn lead_profile(file: &ConfigFile, team: &str) -> Result<String, ConfigError> {
    let written = &team_table(file, team)?.lead;
    let mut matches = team_profiles(file, written);
    match (matches.len(), matches.pop()) {
        (1, Some(profile)) => Ok(profile),
        (found, _) => Err(ConfigError::Team {
            team: team.to_owned(),
            reason: format!("lead {written:?} must match one profile, and matches {found}"),
        }),
    }
}

/// Settles the settings: flags, then the environment, then the profile, then the file's defaults.
pub fn resolve(
    flags: &ModelFlags,
    env: &dyn Environment,
    file: &ConfigFile,
) -> Result<Settings, ConfigError> {
    let team = flags.team.clone().or_else(|| file.team.clone());
    let lead = match &team {
        None => None,
        // `--profile` replaces the leader, so its pattern need not match then.
        Some(_) if flags.profile.is_some() => None,
        Some(name) => Some(lead_profile(file, name)?),
    };
    if let Some(name) = &team {
        team_table(file, name)?;
    }
    let chosen = flags
        .profile
        .clone()
        .or(lead)
        .or_else(|| file.default_profile.clone());
    let profile = match &chosen {
        None => Table::default(),
        Some(name) => {
            file.profiles
                .get(name)
                .cloned()
                .ok_or_else(|| ConfigError::UnknownProfile {
                    name: name.clone(),
                    known: file.profiles.keys().cloned().collect::<Vec<_>>().join(", "),
                })?
        }
    };
    let defaults = file.defaults.clone();
    let base_url = first([
        flags.base_url.clone(),
        env.get(vars::BASE_URL),
        profile.base_url.clone(),
        defaults.base_url.clone(),
    ])
    .ok_or(ConfigError::Missing {
        setting: "endpoint",
        hint: "--base-url, SENDRIL_BASE_URL or base_url in the config file",
    })?;
    let model = first([
        flags.model.clone(),
        env.get(vars::MODEL),
        profile.model.clone(),
        defaults.model.clone(),
    ])
    .ok_or(ConfigError::Missing {
        setting: "model",
        hint: "--model, SENDRIL_MODEL or model in the config file",
    })?;
    let timeout = first([flags.timeout, profile.timeout, defaults.timeout]);
    let context_window = first([
        flags.context_window,
        env_window(env)?,
        profile.context_window,
        defaults.context_window,
    ]);
    if let Some(tokens) = context_window.filter(|tokens| *tokens < MIN_CONTEXT_WINDOW) {
        return Err(ConfigError::WindowTooSmall {
            tokens,
            least: MIN_CONTEXT_WINDOW,
        });
    }
    let mut from_file = Vec::new();
    let mut choose =
        |name: &'static str, flag: Option<bool>, profile: Option<bool>, default: Option<bool>| {
            let configured = profile.or(default).unwrap_or(false);
            if flag.is_none() && configured {
                from_file.push(name);
            }
            flag.unwrap_or(configured)
        };
    let asked = flags.permissions;
    let permissions = Permissions {
        allow_edits: choose(
            "allow-edits",
            asked.allow_edits,
            profile.allow_edits,
            defaults.allow_edits,
        ),
        allow_exec: choose(
            "allow-exec",
            asked.allow_exec,
            profile.allow_exec,
            defaults.allow_exec,
        ),
        unsandboxed: choose(
            "unsandboxed",
            asked.unsandboxed,
            profile.unsandboxed,
            defaults.unsandboxed,
        ),
        allow_secrets: choose(
            "allow-secrets",
            asked.allow_secrets,
            profile.allow_secrets,
            defaults.allow_secrets,
        ),
        web: choose("web", asked.web, profile.web, defaults.web),
        sub_agents: choose(
            "sub-agents",
            asked.sub_agents,
            profile.sub_agents,
            defaults.sub_agents,
        ),
        worktrees: choose(
            "worktrees",
            asked.worktrees,
            profile.worktrees,
            defaults.worktrees,
        ),
        auto_approve: choose(
            "auto-approve",
            asked.auto_approve,
            profile.auto_approve,
            defaults.auto_approve,
        ),
        plan: choose("plan", asked.plan, profile.plan, defaults.plan),
    };
    if asked.unsandboxed == Some(true) && !permissions.allow_exec {
        return Err(ConfigError::Needs {
            setting: "--unsandboxed",
            needs: "--allow-exec",
        });
    }
    if permissions.plan && !permissions.allow_edits && !permissions.allow_exec {
        return Err(ConfigError::Needs {
            setting: "plan",
            needs: "--allow-edits or --allow-exec",
        });
    }
    // A key and a protocol belong to a server: what a table says of its own server does not hold
    // for a URL that came from elsewhere.
    let profile_server = profile.describes(&base_url)
        // A profile without a URL is for the server of the top-level keys.
        && (profile.base_url.is_some() || defaults.describes(&base_url));
    let default_server = defaults.describes(&base_url)
        // An entry of `[[endpoints]]` says all there is to say, also that no key is needed.
        && !(profile_server && profile.endpoint.is_some());
    let endpoint = file
        .endpoints
        .iter()
        .find(|endpoint| root(&endpoint.base_url) == root(&base_url));
    let protocol = first([
        flags.protocol,
        env_protocol(env)?,
        profile.protocol.filter(|_| profile_server),
        defaults.protocol.filter(|_| default_server),
        endpoint.map(Endpoint::spoken),
    ])
    .map(Protocol::wire)
    .or_else(|| WireProtocol::detect(&base_url))
    .unwrap_or_default();
    // The hosted vendor protocols all have native tool calls; the compatible ones are mostly
    // local models, which do better with tools described in the prompt.
    let vendor = matches!(
        protocol,
        WireProtocol::AnthropicMessages | WireProtocol::Gemini | WireProtocol::OpenAiResponses
    );
    // A flag or the environment names a variable and wins; else the profile's way to the key,
    // variable or file, comes before the defaults', and both only for their own server.
    let named = first([flags.api_key_env.clone(), env.get(vars::API_KEY_ENV)]);
    let moved = first([flags.base_url.clone(), env.get(vars::BASE_URL)]).is_some();
    let (api_key_env, api_key_file) = match &named {
        Some(named) => (Some(named.clone()), None),
        None => [
            (profile_server, profile.key()),
            (default_server, defaults.key()),
            (
                true,
                endpoint.map_or(NO_KEY, |endpoint| {
                    (&endpoint.api_key_env, &endpoint.api_key_file)
                }),
            ),
        ]
        .into_iter()
        .find(|(holds, key)| *holds && has_key(*key))
        .map(|(_, (env, file))| (env.clone(), file.clone()))
        .unwrap_or_default(),
    };
    let key_withheld = moved
        && api_key_env.is_none()
        && api_key_file.is_none()
        && (has_key(profile.key()) || has_key(defaults.key()));
    Ok(Settings {
        vision: first([asked.vision, profile.vision, defaults.vision]).unwrap_or(false),
        skill_list: profile.skill_list.or(defaults.skill_list),
        timing: profile.timing.or(defaults.timing),
        protocol,
        team,
        max_steps: first([flags.max_steps, profile.max_steps, defaults.max_steps])
            .filter(|steps| *steps > 0),
        mcp: flags
            .mcp
            .clone()
            .or_else(|| profile.mcp.clone())
            .or_else(|| defaults.mcp.clone()),
        permissions,
        rules: defaults
            .permissions
            .iter()
            .chain(&profile.permissions)
            .map(Rule::harness)
            .collect(),
        from_file,
        base_url,
        model,
        api_key_env,
        api_key_file,
        key_withheld,
        native_tools: first([
            flags.native_tools,
            env_bool(env)?,
            profile.native_tools,
            defaults.native_tools,
        ])
        .unwrap_or(vendor),
        timeout: timeout
            .filter(|seconds| *seconds > 0)
            .map(Duration::from_secs),
        context_window,
        search_url: first([
            flags.search_url.clone(),
            env.get(vars::SEARCH_URL),
            profile.search_url.clone(),
            defaults.search_url.clone(),
        ]),
    })
}

/// Where the config file is: `SENDRIL_CONFIG`, else `$XDG_CONFIG_HOME/sendril/config.toml`, else
/// `~/.config/sendril/config.toml` (the platform's config folder on Windows).
pub fn config_path(env: &dyn Environment, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = env.get(vars::CONFIG) {
        return Some(PathBuf::from(path));
    }
    let base = if cfg!(windows) {
        dirs::config_dir()
    } else {
        env.get("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|home| home.join(".config")))
    };
    base.map(|base| base.join("sendril").join("config.toml"))
}

/// The API key the settings name, read from the environment; `None` when none is named.
pub fn api_key(settings: &Settings, env: &dyn Environment) -> Result<Option<String>, ConfigError> {
    if let Some(name) = &settings.api_key_env {
        return env
            .get(name)
            .map(Some)
            .ok_or_else(|| ConfigError::NoKey(name.clone()));
    }
    let Some(written) = &settings.api_key_file else {
        return Ok(None);
    };
    read_key(&key_path(written, env)?).map(Some)
}

/// Where a key file the config names is. A relative path would depend on where sendril runs.
pub fn key_path(written: &Path, env: &dyn Environment) -> Result<PathBuf, ConfigError> {
    let unusable = |reason| ConfigError::KeyFile {
        path: written.to_path_buf(),
        reason,
    };
    if let Ok(below) = written.strip_prefix("~") {
        let home = env.get("HOME").or_else(|| env.get("USERPROFILE"));
        return home
            .map(|home| PathBuf::from(home).join(below))
            .ok_or_else(|| unusable("there is no home folder for `~`"));
    }
    if written.is_absolute() {
        Ok(written.to_path_buf())
    } else {
        Err(unusable("write an absolute path or start it with `~/`"))
    }
}

/// The key in the file at `path`, without the line break an editor adds.
fn read_key(path: &Path) -> Result<String, ConfigError> {
    let unusable = |reason| ConfigError::KeyFile {
        path: path.to_path_buf(),
        reason,
    };
    let text = std::fs::read_to_string(path).map_err(|_| unusable("it cannot be read"))?;
    let key = text.trim();
    if key.is_empty() || key.contains(['\n', '\r']) {
        return Err(unusable("it must hold the key on one line"));
    }
    Ok(key.to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Default)]
    struct MapEnv(HashMap<&'static str, &'static str>);

    impl Environment for MapEnv {
        fn get(&self, name: &str) -> Option<String> {
            self.0.get(name).map(|value| (*value).to_owned())
        }
    }

    fn file(text: &str) -> ConfigFile {
        ConfigFile::parse(text, Path::new("config.toml")).expect("a valid file")
    }

    fn flags() -> ModelFlags {
        ModelFlags::default()
    }

    #[test]
    fn flags_win_over_environment_profile_and_file() {
        let file = file(
            "base_url = \"http://file/v1\"\nmodel = \"file\"\n\
             [profiles.p]\nmodel = \"profile\"\n",
        );
        let env = MapEnv(HashMap::from([(vars::MODEL, "env")]));
        let mut asked = flags();
        asked.profile = Some("p".into());
        asked.model = Some("flag".into());
        let settings = resolve(&asked, &env, &file).expect("settings");
        assert_eq!(settings.model, "flag");
        assert_eq!(settings.base_url, "http://file/v1");

        asked.model = None;
        assert_eq!(resolve(&asked, &env, &file).expect("settings").model, "env");
        assert_eq!(
            resolve(&asked, &MapEnv::default(), &file)
                .expect("settings")
                .model,
            "profile"
        );
    }

    #[test]
    fn the_default_profile_applies_without_the_flag() {
        let file = file(
            "default_profile = \"omlx\"\n[profiles.omlx]\nbase_url = \"http://x/v1\"\n\
             model = \"m\"\nnative_tools = true\ntimeout = 60\n",
        );
        let settings = resolve(&flags(), &MapEnv::default(), &file).expect("settings");
        assert!(settings.native_tools);
        assert_eq!(settings.timeout, Some(Duration::from_secs(60)));
    }

    #[test]
    fn a_text_tools_flag_beats_a_native_profile() {
        let file = file("native_tools = true\nbase_url = \"http://x\"\nmodel = \"m\"\n");
        let mut asked = flags();
        asked.native_tools = Some(false);
        assert!(
            !resolve(&asked, &MapEnv::default(), &file)
                .expect("settings")
                .native_tools
        );
    }

    #[test]
    fn the_context_window_follows_the_usual_precedence() {
        let file = file(
            "base_url = \"http://x\"\nmodel = \"m\"\ncontext_window = 8192\n\
             [profiles.p]\ncontext_window = 16384\n",
        );
        let resolved = |asked: &ModelFlags, env: &MapEnv| {
            resolve(asked, env, &file).expect("settings").context_window
        };
        assert_eq!(resolved(&flags(), &MapEnv::default()), Some(8192));
        let mut asked = flags();
        asked.profile = Some("p".into());
        assert_eq!(resolved(&asked, &MapEnv::default()), Some(16384));
        let env = MapEnv(HashMap::from([(vars::CONTEXT_WINDOW, "32_768")]));
        assert_eq!(resolved(&asked, &env), Some(32768));
        asked.context_window = Some(4096);
        assert_eq!(resolved(&asked, &env), Some(4096));
        let none = ConfigFile::parse("base_url = \"http://x\"\nmodel = \"m\"", Path::new("c"))
            .expect("file");
        assert_eq!(
            resolve(&flags(), &MapEnv::default(), &none)
                .expect("settings")
                .context_window,
            None,
            "unset means: ask the endpoint"
        );
    }

    #[test]
    fn a_bad_or_tiny_context_window_is_refused() {
        let file = file("base_url = \"http://x\"\nmodel = \"m\"\n");
        let env = MapEnv(HashMap::from([(vars::CONTEXT_WINDOW, "lots")]));
        assert!(matches!(
            resolve(&flags(), &env, &file),
            Err(ConfigError::BadNumber { .. })
        ));
        let mut asked = flags();
        asked.context_window = Some(100);
        assert!(matches!(
            resolve(&asked, &MapEnv::default(), &file),
            Err(ConfigError::WindowTooSmall { tokens: 100, .. })
        ));
    }

    #[test]
    fn missing_endpoint_and_model_are_named() {
        let error = resolve(&flags(), &MapEnv::default(), &ConfigFile::default()).unwrap_err();
        assert!(matches!(
            error,
            ConfigError::Missing {
                setting: "endpoint",
                ..
            }
        ));
        let mut asked = flags();
        asked.base_url = Some("http://x".into());
        let error = resolve(&asked, &MapEnv::default(), &ConfigFile::default()).unwrap_err();
        assert!(matches!(
            error,
            ConfigError::Missing {
                setting: "model",
                ..
            }
        ));
    }

    #[test]
    fn an_unknown_profile_lists_the_known_ones() {
        let file = file("[profiles.a]\nmodel = \"m\"\n");
        let mut asked = flags();
        asked.profile = Some("b".into());
        let error = resolve(&asked, &MapEnv::default(), &file).unwrap_err();
        assert_eq!(
            error,
            ConfigError::UnknownProfile {
                name: "b".into(),
                known: "a".into()
            }
        );
    }

    #[test]
    fn a_misspelt_key_in_the_file_is_an_error() {
        assert!(matches!(
            ConfigFile::parse("modle = \"x\"", Path::new("c.toml")),
            Err(ConfigError::Invalid { .. })
        ));
    }

    #[test]
    fn a_missing_file_is_an_empty_configuration() {
        let folder = tempfile::tempdir().expect("tempdir");
        let loaded = ConfigFile::load(&folder.path().join("none.toml")).expect("empty");
        assert_eq!(loaded, ConfigFile::default());
    }

    #[test]
    fn the_native_tools_variable_must_be_a_boolean() {
        let env = MapEnv(HashMap::from([(vars::NATIVE_TOOLS, "maybe")]));
        let mut asked = flags();
        asked.base_url = Some("http://x".into());
        asked.model = Some("m".into());
        assert!(matches!(
            resolve(&asked, &env, &ConfigFile::default()),
            Err(ConfigError::BadBool { .. })
        ));
    }

    #[test]
    fn the_key_is_read_from_the_named_variable_and_an_unset_one_is_an_error() {
        let settings = Settings {
            base_url: "http://x".into(),
            model: "m".into(),
            api_key_env: Some("MY_KEY".into()),
            native_tools: false,
            timeout: None,
            context_window: None,
            ..Settings::default()
        };
        let env = MapEnv(HashMap::from([("MY_KEY", "secret")]));
        assert_eq!(api_key(&settings, &env), Ok(Some("secret".into())));
        assert_eq!(
            api_key(&settings, &MapEnv::default()),
            Err(ConfigError::NoKey("MY_KEY".into()))
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_config_path_follows_the_override_then_xdg_then_home() {
        let home = Path::new("/home/me");
        let env = MapEnv(HashMap::from([(vars::CONFIG, "/etc/s.toml")]));
        assert_eq!(
            config_path(&env, Some(home)),
            Some(PathBuf::from("/etc/s.toml"))
        );
        let env = MapEnv(HashMap::from([("XDG_CONFIG_HOME", "/xdg")]));
        assert_eq!(
            config_path(&env, Some(home)),
            Some(PathBuf::from("/xdg/sendril/config.toml"))
        );
        assert_eq!(
            config_path(&MapEnv::default(), Some(home)),
            Some(PathBuf::from("/home/me/.config/sendril/config.toml"))
        );
    }

    #[test]
    fn the_file_can_grant_and_a_flag_takes_it_back() {
        let file = file(
            "base_url = \"http://x\"\nmodel = \"m\"\nallow_edits = true\nweb = true\nmax_steps = 9\n\
             [profiles.careful]\nallow_edits = false\n",
        );
        let mut asked = flags();
        let settings = resolve(&asked, &MapEnv::default(), &file).expect("settings");
        assert!(settings.permissions.allow_edits && settings.permissions.web);
        assert!(!settings.permissions.allow_exec && !settings.permissions.auto_approve);
        assert_eq!(settings.from_file, ["allow-edits", "web"]);
        assert_eq!(settings.max_steps, Some(9));

        asked.permissions.web = Some(false);
        asked.profile = Some("careful".into());
        let settings = resolve(&asked, &MapEnv::default(), &file).expect("settings");
        assert_eq!(settings.permissions, Permissions::default());
        assert!(settings.from_file.is_empty());
    }

    #[test]
    fn a_plan_and_unsandboxed_need_what_they_act_on() {
        let file = file("base_url = \"http://x\"\nmodel = \"m\"\n");
        for (plan, unsandboxed) in [(Some(true), None), (None, Some(true))] {
            let mut asked = flags();
            asked.permissions.plan = plan;
            asked.permissions.unsandboxed = unsandboxed;
            assert!(matches!(
                resolve(&asked, &MapEnv::default(), &file),
                Err(ConfigError::Needs { .. })
            ));
            asked.permissions.allow_exec = Some(true);
            resolve(&asked, &MapEnv::default(), &file).expect("settings");
        }
    }

    #[test]
    fn an_unknown_key_in_a_profile_is_an_error_too() {
        assert!(matches!(
            ConfigFile::parse("[profiles.a]\nallow_edit = true", Path::new("c.toml")),
            Err(ConfigError::Invalid { .. })
        ));
    }

    #[test]
    fn permission_rules_of_the_top_and_the_profile_both_apply_and_typos_are_errors() {
        let file = ConfigFile::parse(
            "default_profile = \"p\"\n\
             [[permissions]]\ntool = \"exec\"\npattern = \"rm*\"\npermission = \"deny\"\n\
             [profiles.p]\nbase_url = \"http://h\"\nmodel = \"m\"\n\
             [[profiles.p.permissions]]\ntool = \"*\"\npermission = \"ask\"\n",
            Path::new("c.toml"),
        )
        .expect("a file");
        let settings = resolve(&flags(), &MapEnv::default(), &file).expect("ok");
        let rules: Vec<_> = settings
            .rules
            .iter()
            .map(|rule| (rule.tool.as_str(), rule.permission))
            .collect();
        assert_eq!(rules, [("exec", Permission::Deny), ("*", Permission::Ask)]);
        for wrong in [
            "[[permissions]]\ntool = \"exec\"\npatern = \"ls\"\npermission = \"allow\"\n",
            "[[permissions]]\ntool = \"exec\"\npermission = \"always\"\n",
        ] {
            assert!(
                ConfigFile::parse(wrong, Path::new("c.toml")).is_err(),
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_key_can_be_read_from_a_file_named_by_a_profile() {
        let home = tempfile::tempdir().expect("temp folder");
        std::fs::write(home.path().join("key"), "from-the-file\n").expect("key file");
        let text = home.path().to_str().expect("utf-8").to_owned();
        let env = HomeEnv(text);
        let file = file(
            "api_key_env = \"DEFAULT_KEY\"\nmodel = \"m\"\nbase_url = \"http://127.0.0.1:1/v1\"\n\
             [profiles.spark]\napi_key_file = \"~/key\"",
        );
        let flags = ModelFlags {
            profile: Some("spark".into()),
            ..ModelFlags::default()
        };
        let settings = resolve(&flags, &env, &file).expect("settings");
        assert_eq!(settings.api_key_env, None);
        assert_eq!(api_key(&settings, &env), Ok(Some("from-the-file".into())));
    }

    #[test]
    fn a_key_file_must_be_absolute_and_hold_one_line() {
        let settings = |path: &Path| Settings {
            api_key_file: Some(path.to_path_buf()),
            ..Settings::default()
        };
        let env = MapEnv::default();
        assert!(matches!(
            api_key(&settings(Path::new("keys/spark")), &env),
            Err(ConfigError::KeyFile { .. })
        ));
        let folder = tempfile::tempdir().expect("temp folder");
        let path = folder.path().join("key");
        for content in ["", "one\ntwo\n"] {
            std::fs::write(&path, content).expect("key file");
            assert!(matches!(
                api_key(&settings(&path), &env),
                Err(ConfigError::KeyFile { .. })
            ));
        }
    }

    struct HomeEnv(String);

    impl Environment for HomeEnv {
        fn get(&self, name: &str) -> Option<String> {
            (name == "HOME").then(|| self.0.clone())
        }
    }

    const SPARK: &str = "[[endpoints]]\nname = \"spark\"\nbase_url = \"http://spark:8000\"\n\
                         api_key_env = \"SPARK_KEY\"\n";

    #[test]
    fn a_profile_takes_the_address_and_key_of_the_endpoint_it_names() {
        let file = file(&format!(
            "{SPARK}[profiles.a]\nendpoint = \"spark\"\nmodel = \"m\"\n\
             [profiles.b]\nendpoint = \"spark\"\nmodel = \"m\"\napi_key_env = \"OTHER\"\n"
        ));
        let a = &file.profiles["a"];
        assert_eq!(a.base_url.as_deref(), Some("http://spark:8000/v1"));
        assert_eq!(a.protocol, Some(Protocol::Openai));
        assert_eq!(a.api_key_env.as_deref(), Some("SPARK_KEY"));
        assert_eq!(file.profiles["b"].api_key_env.as_deref(), Some("OTHER"));
    }

    #[test]
    fn a_profile_naming_no_single_endpoint_or_also_an_address_is_refused() {
        for text in [
            "[profiles.a]\nendpoint = \"gone\"\n".to_owned(),
            format!("{SPARK}{SPARK}[profiles.a]\nendpoint = \"spark\"\n"),
            format!("{SPARK}[profiles.a]\nendpoint = \"spark\"\nbase_url = \"http://other/v1\"\n"),
        ] {
            assert!(
                matches!(
                    ConfigFile::parse(&text, Path::new("config.toml")),
                    Err(ConfigError::Invalid { .. })
                ),
                "{text}"
            );
        }
    }

    const TWO_SERVERS: &str = "\
        endpoint = \"hosted\"\nmodel = \"m\"\ndefault_profile = \"mine\"\n\
        [profiles.mine]\nbase_url = \"https://own.example/v1\"\napi_key_env = \"OWN\"\n\
        protocol = \"responses\"\n\
        [profiles.local]\nendpoint = \"here\"\n\
        [profiles.keyed]\napi_key_env = \"KEYED\"\n\
        [profiles.bare]\nbase_url = \"http://127.0.0.1:9/v1\"\n\
        [[endpoints]]\nname = \"hosted\"\nbase_url = \"https://hosted.example\"\n\
        api_key_file = \"/keys/hosted\"\n\
        [[endpoints]]\nname = \"here\"\nbase_url = \"http://127.0.0.1:8\"\n";

    #[test]
    fn a_key_goes_only_to_the_server_it_belongs_to() {
        let file = ConfigFile::parse(TWO_SERVERS, Path::new("c.toml")).expect("config");
        let resolved = |profile: Option<&str>, url: Option<&str>| {
            let flags = ModelFlags {
                profile: profile.map(str::to_owned),
                base_url: url.map(str::to_owned),
                ..ModelFlags::default()
            };
            resolve(&flags, &MapEnv::default(), &file).expect("settings")
        };
        let own = resolved(None, None);
        assert_eq!(own.api_key_env.as_deref(), Some("OWN"));
        assert_eq!(own.protocol, WireProtocol::OpenAiResponses);
        // The same server written otherwise.
        let same = resolved(None, Some("https://own.example/"));
        assert_eq!(same.api_key_env.as_deref(), Some("OWN"));

        // Another server gets neither the profile's key nor the default one.
        let other = resolved(None, Some("https://other.example/v1"));
        assert_eq!((&other.api_key_env, &other.api_key_file), (&None, &None));
        assert_eq!(other.protocol, WireProtocol::OpenAiChat);
        assert!(other.key_withheld && !own.key_withheld);
        // Nor the key of a profile that leaves the URL to the top-level keys.
        let moved = resolved(Some("keyed"), Some("https://other.example/v1"));
        assert_eq!(moved.api_key_env, None);
        assert!(moved.key_withheld);
        let at_home = resolved(Some("keyed"), None);
        assert_eq!(at_home.api_key_env.as_deref(), Some("KEYED"));
        for profile in ["local", "bare"] {
            let settings = resolved(Some(profile), None);
            assert_eq!(settings.api_key_file, None, "{profile}");
            assert!(!settings.key_withheld, "{profile}");
        }
        // One the file knows gets its own.
        let hosted = resolved(None, Some("https://hosted.example/v1"));
        assert_eq!(hosted.api_key_file, Some("/keys/hosted".into()));
        assert_eq!(hosted.api_key_env, None);
    }

    #[test]
    fn a_default_key_without_a_server_is_for_profiles_that_give_a_url() {
        let file = ConfigFile::parse(
            "api_key_env = \"ANY\"\n[profiles.p]\nbase_url = \"https://a.example\"\nmodel = \"m\"\n",
            Path::new("c.toml"),
        )
        .expect("config");
        let flags = ModelFlags {
            profile: Some("p".into()),
            ..ModelFlags::default()
        };
        let settings = resolve(&flags, &MapEnv::default(), &file).expect("settings");
        assert_eq!(settings.api_key_env.as_deref(), Some("ANY"));
    }

    #[test]
    fn every_key_of_the_file_is_known_in_use_or_not() {
        let file = ConfigFile::parse(TWO_SERVERS, Path::new("c.toml")).expect("config");
        let (variables, files) = file.keys();
        assert_eq!(variables, ["KEYED", "OWN"]);
        assert!(files.contains(&PathBuf::from("/keys/hosted")));
    }
}
