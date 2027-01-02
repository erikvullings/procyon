//! The command line: flags and their conversion to the settings of a run.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

use crate::config::{Choices, ConfigFile, ModelFlags, Protocol, Settings};
use crate::session::RunOptions;

/// The text `--help` ends with: what the program does not do yet.
const AFTER_HELP: &str = "\
SAFETY
  Read-only by default: the agent can list, read and search files in the workspace, and nothing
  else. --allow-edits lets it change files (each change is shown as a diff and asked about),
  --allow-exec lets it run shell commands (each asked about). --auto-approve answers every
  question with yes, except for commands that are plainly dangerous (sudo, deleting your home
  folder, ...), which are refused.

  Commands run in an operating-system sandbox (Seatbelt on macOS, bubblewrap on Linux, an
  AppContainer on Windows): they can write only in the workspace and the temp folder, cannot
  read credential folders (~/.ssh, ~/.aws, ...) and have no network. A command may ask for the network or to leave the sandbox;
  you are asked, and under --auto-approve such a command is refused. On Windows the sandbox cannot read the rest of your
  profile either, so tools installed there (rustup, per-user Node) need --unsandboxed, and an
  access entry for it stays on the workspace folder. Where there is no sandbox
  (Linux without bwrap) --allow-exec refuses to start unless you also give
  --unsandboxed, which runs commands with your own rights, in the workspace as their working
  folder. Without a terminal and without --auto-approve every question is declined, so a run
  never waits. Secret-looking files (.env, keys, ...) and credential folders are never read or
  written, and nothing outside the workspace is touched by the file tools.

  --sub-agents lets it hand jobs to sub-agents, which may do what the run may, in the workspace.
  With --worktrees, in a git repository one that changes things works in a git worktree of its own
  (without secret and ignored files); its changes are merged back and overlaps are reported.

  --web lets it read public web pages (never this machine or your network). --mcp FILE starts the
  servers the file lists: they run with your rights, outside the sandbox; each call is asked about.

CONFIG
  ~/.config/sendril/config.toml (SENDRIL_CONFIG overrides) may hold every setting of run, at the
  top and in [profiles.NAME] tables for --profile, so also what the agent may do; a --no-... flag
  takes that back. A file in the workspace is never read. `sendril config refresh` fills it with
  the models of the local servers and of [[endpoints]] entries; a first run without a file and
  without an endpoint does the same. Environment:
  SENDRIL_BASE_URL, SENDRIL_MODEL, SENDRIL_API_KEY_ENV, SENDRIL_PROTOCOL, SENDRIL_NATIVE_TOOLS,
  SENDRIL_CONTEXT_WINDOW, SENDRIL_SEARCH_URL. Flags win over both. The file never holds a key, only the name of the variable
  that does.

TEAMS
  [teams.NAME] has lead = \"PROFILE\" and [teams.NAME.members] NAME = \"PROFILE\" (or a list: any
  free one). A member is an agent file (agents/NAME.md) or a built-in role: architect, executor,
  reviewer (cannot write) or tester (its file changes are thrown away). --team NAME, team = \"NAME\"
  or /team NAME in a chat takes one. calls_per_machine (default 1) limits the model calls at once
  on one host.

LONG RUNS
  The model's context window is --context-window, else what the endpoint reports (oMLX, vLLM and
  LM Studio do; Ollama's /v1 does not), else 32768 tokens. When a call has used more than 80% of
  it, the older steps are summarised by the model itself and replaced by that summary; the task
  and the newest steps stay as they were. Each compaction is a line on stderr, a step in the
  trajectory and counted as \"compactions\" in the --json report.

EXIT CODES
  0 answered   1 ended without an answer   2 bad usage or settings   3 the endpoint failed";

/// `sendril`: a command-line coding agent.
#[derive(Debug, Parser)]
#[command(name = "sendril", version, about, after_help = AFTER_HELP)]
pub struct Cli {
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// The commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run one task and print the answer
    Run(Box<RunArgs>),
    /// Talk with the agent, message by message; the conversation is saved
    Chat(Box<ChatArgs>),
    /// List the saved chats
    Sessions,
    /// Create and refresh the config file
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Show and check the teams of the config file
    #[command(subcommand)]
    Team(TeamCommand),
}

/// The commands of `sendril team`.
#[derive(Debug, Clone, Subcommand)]
pub enum TeamCommand {
    /// List the teams
    List,
    /// Print each member's profile, model and endpoint
    Show {
        /// The team
        name: String,
    },
    /// Say which endpoints answer and serve their model
    Check {
        /// The team
        name: String,
    },
}

/// The commands of `sendril config`.
#[derive(Debug, Clone, Copy, Subcommand)]
pub enum ConfigCommand {
    /// Ask the local model servers for their models and write them, and any missing default, to
    /// the config file; what is already there is never changed
    Refresh,
    /// Print where the config file is
    Path,
}

/// The flags of `sendril chat`: those of `run`, the task being the optional first message.
#[derive(Debug, Clone, Args)]
pub struct ChatArgs {
    /// Flags shared with `run`.
    #[command(flatten)]
    pub run: RunArgs,

    /// Go on with the latest chat of this workspace
    #[arg(long = "continue", conflicts_with = "resume")]
    pub resume_latest: bool,

    /// Go on with the chat of this id (see `sendril sessions`)
    #[arg(long, value_name = "ID")]
    pub resume: Option<String>,
}

/// The flags of `sendril run`.
#[derive(Debug, Clone, Args)]
pub struct RunArgs {
    /// The task, in one message
    pub task: Option<String>,

    /// Do the task as this agent of the workspace (`agents/NAME.md`); in a chat, type /NAME
    #[arg(long, value_name = "NAME")]
    pub agent: Option<String>,

    /// Ask no model unless this tool can be used (e.g. exec, web_fetch); repeat it or separate
    /// names with commas
    #[arg(long = "require", value_name = "TOOL", value_delimiter = ',')]
    pub requires: Vec<String>,

    /// OpenAI-compatible endpoint, with or without /v1 (e.g. http://127.0.0.1:11434/v1)
    #[arg(long)]
    pub base_url: Option<String>,

    /// The model to ask
    #[arg(long)]
    pub model: Option<String>,

    /// Environment variable that holds the API key (the key itself is never printed or saved)
    #[arg(long, value_name = "VAR")]
    pub api_key_env: Option<String>,

    /// The endpoint's wire protocol (default: anthropic or gemini by the address, else openai)
    #[arg(long, value_name = "NAME")]
    pub protocol: Option<Protocol>,

    /// The endpoint takes native tool calls (the default for anthropic, gemini and responses)
    #[arg(long, conflicts_with = "text_tools")]
    pub native_tools: bool,

    /// Describe the tools in the prompt instead (the default; weaker models do better with it)
    #[arg(long)]
    pub text_tools: bool,

    /// Use the [profiles.NAME] table of the config file
    #[arg(long, value_name = "NAME")]
    pub profile: Option<String>,

    /// Work as the [teams.NAME] of the config file: its lead delegates to its members
    #[arg(long, value_name = "NAME")]
    pub team: Option<String>,

    /// The folder the agent works in
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub workspace: PathBuf,

    /// Let the agent create, change, move, copy and delete files
    #[arg(long, overrides_with = "no_allow_edits")]
    pub allow_edits: bool,

    /// Turn --allow-edits off when the config file has it on
    #[arg(long)]
    pub no_allow_edits: bool,

    /// Let the agent run shell commands, in a sandbox that writes only in the workspace
    #[arg(long, overrides_with = "no_allow_exec")]
    pub allow_exec: bool,

    /// Turn --allow-exec off when the config file has it on
    #[arg(long)]
    pub no_allow_exec: bool,

    /// Run commands with your own rights, outside the sandbox (needed where there is none)
    #[arg(long, overrides_with = "no_unsandboxed")]
    pub unsandboxed: bool,

    /// Turn --unsandboxed off when the config file has it on
    #[arg(long)]
    pub no_unsandboxed: bool,

    /// Let commands read secret files (.env, keys) and the API key variable
    #[arg(long, overrides_with = "no_allow_secrets")]
    pub allow_secrets: bool,

    /// Turn --allow-secrets off when the config file has it on
    #[arg(long)]
    pub no_allow_secrets: bool,

    /// Let the agent read public web pages
    #[arg(long, overrides_with = "no_web")]
    pub web: bool,

    /// Turn --web off when the config file has it on
    #[arg(long)]
    pub no_web: bool,

    /// SearXNG instance for web searches (with --web)
    #[arg(long, value_name = "URL")]
    pub search_url: Option<String>,

    /// Let the agent hand jobs to sub-agents, which may do what it may
    #[arg(long, overrides_with = "no_sub_agents")]
    pub sub_agents: bool,

    /// Turn --sub-agents off when the config file has it on
    #[arg(long)]
    pub no_sub_agents: bool,

    /// Give each sub-agent that changes things its own git worktree (a build each, on disk)
    #[arg(long, overrides_with = "no_worktrees")]
    pub worktrees: bool,

    /// Turn --worktrees off when the config file has it on
    #[arg(long)]
    pub no_worktrees: bool,

    /// Offer the tools of the MCP servers this file lists ({"mcpServers": {...}})
    #[arg(long, value_name = "FILE")]
    pub mcp: Option<PathBuf>,

    /// Plan first: the agent only reads until you approve its plan
    #[arg(long, overrides_with = "no_plan")]
    pub plan: bool,

    /// Turn --plan off when the config file has it on
    #[arg(long)]
    pub no_plan: bool,

    /// The model can look at images (read_file then shows or describes them)
    #[arg(long, overrides_with = "no_vision")]
    pub vision: bool,

    /// Turn --vision off when the config file has it on
    #[arg(long)]
    pub no_vision: bool,

    /// Answer every question with yes
    #[arg(long, overrides_with = "no_auto_approve")]
    pub auto_approve: bool,

    /// Turn --auto-approve off when the config file has it on
    #[arg(long)]
    pub no_auto_approve: bool,

    /// Stop after this many model calls that made tool calls (default: no limit)
    #[arg(long, value_name = "N")]
    pub max_steps: Option<usize>,

    /// Stop the whole run after this many seconds
    #[arg(long, value_name = "SECONDS")]
    pub timeout: Option<u64>,

    /// The model's context window in tokens; the history is summarised to stay inside it
    /// (default: what the endpoint reports, else 32768)
    #[arg(long, value_name = "TOKENS")]
    pub context_window: Option<u64>,

    /// Print one JSON report on stdout instead of the answer
    #[arg(long)]
    pub json: bool,

    /// Write what the run did as JSON lines
    #[arg(long, value_name = "FILE")]
    pub trajectory: Option<PathBuf>,

    /// Write what the run did as a Harbor ATIF v1.8 document
    #[arg(long, value_name = "FILE")]
    pub atif: Option<PathBuf>,
}

impl RunArgs {
    /// The model flags, for the settings to resolve.
    pub fn model_flags(&self) -> ModelFlags {
        ModelFlags {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            api_key_env: self.api_key_env.clone(),
            protocol: self.protocol,
            native_tools: match (self.native_tools, self.text_tools) {
                (true, _) => Some(true),
                (false, true) => Some(false),
                (false, false) => None,
            },
            timeout: self.timeout,
            profile: self.profile.clone(),
            team: self.team.clone(),
            context_window: self.context_window,
            search_url: self.search_url.clone(),
            max_steps: self.max_steps,
            mcp: self.mcp.clone(),
            permissions: Choices {
                allow_edits: choice(self.allow_edits, self.no_allow_edits),
                allow_exec: choice(self.allow_exec, self.no_allow_exec),
                unsandboxed: choice(self.unsandboxed, self.no_unsandboxed),
                allow_secrets: choice(self.allow_secrets, self.no_allow_secrets),
                web: choice(self.web, self.no_web),
                sub_agents: choice(self.sub_agents, self.no_sub_agents),
                worktrees: choice(self.worktrees, self.no_worktrees),
                auto_approve: choice(self.auto_approve, self.no_auto_approve),
                plan: choice(self.plan, self.no_plan),
                vision: choice(self.vision, self.no_vision),
            },
        }
    }

    /// What the run may do, from the resolved settings (flag, environment, profile or file).
    pub fn run_options(&self, settings: &Settings, file: &ConfigFile) -> RunOptions {
        let permissions = settings.permissions;
        let (mut api_key_envs, mut api_key_files) = file.keys();
        api_key_envs.extend(settings.api_key_env.clone());
        api_key_files.extend(settings.api_key_file.clone());
        RunOptions {
            agent: self.agent.clone(),
            requires: self.requires.clone(),
            skill_list: settings.skill_list.unwrap_or(true),
            timing: settings.timing.unwrap_or(true),
            workspace: self.workspace.clone(),
            allow_edits: permissions.allow_edits,
            allow_exec: permissions.allow_exec,
            unsandboxed: permissions.unsandboxed,
            allow_secrets: permissions.allow_secrets,
            api_key_envs,
            // One that cannot be resolved is not used, and has nothing to hide.
            api_key_files: api_key_files
                .iter()
                .filter_map(|written| {
                    crate::config::key_path(written, &crate::config::ProcessEnv).ok()
                })
                .collect(),
            rules: settings.rules.clone(),
            mechanism: None,
            auto_approve: permissions.auto_approve,
            plan: permissions.plan,
            web: permissions.web,
            sub_agents: permissions.sub_agents,
            worktrees: permissions.worktrees,
            vision: settings.vision,
            max_steps: settings.max_steps,
            timeout: settings.timeout,
            context_window: settings.context_window,
        }
    }
}

/// What a flag and its opposite say: the one given, or nothing.
fn choice(yes: bool, no: bool) -> Option<bool> {
    (yes || no).then_some(yes)
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::*;

    fn parse(args: &[&str]) -> Result<RunArgs, clap::Error> {
        let mut all = vec!["sendril", "run"];
        all.extend_from_slice(args);
        Cli::try_parse_from(all).map(|cli| match cli.command {
            Command::Run(args) => *args,
            _ => panic!("run was asked for"),
        })
    }

    #[test]
    fn the_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn a_task_alone_names_nothing() {
        let args = parse(&["list the files"]).expect("parsed");
        assert_eq!(args.task.as_deref(), Some("list the files"));
        assert_eq!(args.workspace, PathBuf::from("."));
        assert_eq!(args.model_flags(), ModelFlags::default());
    }

    #[test]
    fn the_last_of_a_flag_and_its_opposite_wins() {
        let off = parse(&["t", "--web", "--no-web"]).expect("parsed");
        assert_eq!(off.model_flags().permissions.web, Some(false));
        let on = parse(&["t", "--no-web", "--web"]).expect("parsed");
        assert_eq!(on.model_flags().permissions.web, Some(true));
    }

    #[test]
    fn every_flag_reaches_its_setting() {
        let args = parse(&[
            "task",
            "--base-url",
            "http://x/v1",
            "--model",
            "m",
            "--api-key-env",
            "KEY",
            "--native-tools",
            "--profile",
            "p",
            "--workspace",
            "/w",
            "--allow-edits",
            "--allow-exec",
            "--unsandboxed",
            "--auto-approve",
            "--max-steps",
            "7",
            "--timeout",
            "90",
            "--context-window",
            "4096",
            "--json",
            "--trajectory",
            "t.jsonl",
            "--atif",
            "t.json",
        ])
        .expect("parsed");
        let flags = args.model_flags();
        assert_eq!(flags.base_url.as_deref(), Some("http://x/v1"));
        assert_eq!(flags.model.as_deref(), Some("m"));
        assert_eq!(flags.api_key_env.as_deref(), Some("KEY"));
        assert_eq!(flags.native_tools, Some(true));
        assert_eq!(flags.timeout, Some(90));
        assert_eq!(flags.context_window, Some(4096));
        assert_eq!(flags.profile.as_deref(), Some("p"));
        let mut file = crate::config::ConfigFile::default();
        file.defaults.web = Some(false);
        file.profiles
            .insert("p".into(), crate::config::Table::default());
        let settings = crate::config::resolve(&flags, &NoEnv, &file).expect("settings");
        let options = args.run_options(&settings, &ConfigFile::default());
        assert!(options.allow_edits && options.allow_exec && options.auto_approve);
        assert!(options.unsandboxed);
        assert_eq!(options.max_steps, Some(7));
        assert_eq!(options.workspace, PathBuf::from("/w"));
        assert!(args.json);
        assert_eq!(args.trajectory, Some(PathBuf::from("t.jsonl")));
        assert_eq!(args.atif, Some(PathBuf::from("t.json")));
    }

    #[test]
    fn required_tools_are_repeated_or_listed() {
        let args = parse(&["t", "--require", "exec,web_fetch", "--require", "task"]);
        assert_eq!(
            args.expect("parsed").requires,
            ["exec", "web_fetch", "task"]
        );
    }

    #[test]
    fn native_and_text_tools_exclude_each_other() {
        assert!(parse(&["t", "--native-tools", "--text-tools"]).is_err());
        let text = parse(&["t", "--text-tools"]).expect("parsed");
        assert_eq!(text.model_flags().native_tools, Some(false));
    }

    #[test]
    fn without_a_context_window_the_endpoint_is_asked_and_the_help_names_the_fallback() {
        let args = parse(&["t"]).expect("parsed");
        assert_eq!(args.context_window, None);
        assert!(parse(&["t", "--context-window", "many"]).is_err());
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains("--context-window"), "{help}");
        assert!(
            help.contains(&crate::window::DEFAULT_CONTEXT_WINDOW.to_string()),
            "{help}"
        );
        assert!(help.contains("SENDRIL_CONTEXT_WINDOW"), "{help}");
    }

    #[test]
    fn the_help_describes_the_sandbox_and_its_opt_out() {
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains("operating-system sandbox"), "{help}");
        assert!(!help.contains("NO operating-system sandbox"), "{help}");
        assert!(help.contains("--unsandboxed"), "{help}");
        assert!(help.contains("Read-only by default"));
    }

    struct NoEnv;

    impl crate::config::Environment for NoEnv {
        fn get(&self, _: &str) -> Option<String> {
            None
        }
    }
}
