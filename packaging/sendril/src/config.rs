//! Where a run's settings come from: flags, the environment, a profile and the config file, in
//! that order. The file holds the *name* of the variable with the key, never the key.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sendril_agent::{Permission, PermissionRule};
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
    /// The endpoint's base URL.
    pub base_url: Option<String>,
    /// The model.
    pub model: Option<String>,
    /// The variable that holds the key.
    pub api_key_env: Option<String>,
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
    /// `--auto-approve`.
    pub auto_approve: Option<bool>,
    /// `--plan`.
    pub plan: Option<bool>,
    /// `--vision`.
    pub vision: Option<bool>,
    /// Whether the prompt lists the skills by name (the default); without, the model searches them.
    pub skill_list: Option<bool>,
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
    /// What its profiles are named after (`name/model`), to tell machines apart.
    pub name: Option<String>,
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
        Ok(file)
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

/// Settles the settings: flags, then the environment, then the profile, then the file's defaults.
pub fn resolve(
    flags: &ModelFlags,
    env: &dyn Environment,
    file: &ConfigFile,
) -> Result<Settings, ConfigError> {
    let team = flags.team.clone().or_else(|| file.team.clone());
    let lead = match &team {
        None => None,
        Some(name) => Some(team_table(file, name)?.lead.clone()),
    };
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
    let protocol = first([
        flags.protocol,
        env_protocol(env)?,
        profile.protocol,
        defaults.protocol,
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
    Ok(Settings {
        vision: first([asked.vision, profile.vision, defaults.vision]).unwrap_or(false),
        skill_list: profile.skill_list.or(defaults.skill_list),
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
        api_key_env: first([
            flags.api_key_env.clone(),
            env.get(vars::API_KEY_ENV),
            profile.api_key_env.clone(),
            defaults.api_key_env.clone(),
        ]),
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
    let Some(name) = &settings.api_key_env else {
        return Ok(None);
    };
    env.get(name)
        .map(Some)
        .ok_or_else(|| ConfigError::NoKey(name.clone()))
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
}
