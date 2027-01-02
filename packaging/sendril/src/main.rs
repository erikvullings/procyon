//! `sendril`: a command-line coding agent on the `sendril-agent` harness.
//!
//! `sendril run "<task>"` asks a model, through any OpenAI-compatible endpoint, to do one task in
//! a folder. It is read-only unless told otherwise; see `sendril --help` for the safety model.

mod approval;
mod background;
mod changes;
mod chat;
mod cli;
mod commands;
mod config;
mod contract;
mod endpoint;
mod error;
mod files;
mod input;
mod limit;
mod mcp;
mod model;
#[cfg_attr(not(unix), allow(dead_code))]
mod notebar;
mod pick;
mod piped;
mod refresh;
mod report;
mod roles;
mod session;
mod sessions;
mod shown;
mod steer;
mod stop;
mod subagents;
mod team;
#[cfg(test)]
mod testing;
mod thinking;
mod timing;
mod turns;
mod web;
mod window;
mod workspace;
mod worktree;

use std::io::{IsTerminal as _, Write as _};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser as _;
use sendril_agent::os_sandbox::Mechanism;
use sendril_agent::trajectory::Trajectory;
use sendril_agent::{ToolCalling, WebAccess, WebSearch};
use sendril_llm::ReqwestLlmProbeTransport;

use crate::approval::{Approver, AutoApprove, Decline, Terminal};
use crate::background::Background;
use crate::chat::Chat;
use crate::cli::{Cli, Command, ConfigCommand, RunArgs, TeamCommand};
use crate::config::{ConfigFile, Environment as _, ProcessEnv, Settings, vars};
use crate::error::{CliError, Exit};
use crate::input::{EditedLines, SharedLines, stdin_lines};
use crate::mcp::Servers;
use crate::report::Files;
use crate::session::{Console, Services};
use crate::sessions::{Session, Sessions};
use crate::shown::visible;
use crate::stop::{Ending, Stop};
use crate::web::{PublicWeb, Searxng};

/// Prints the answer on stdout and everything else on stderr.
struct StdConsole {
    json: bool,
    stop: Stop,
}

impl Console for StdConsole {
    fn answer(&self, line: &str) {
        if !self.json {
            // Whoever read the answer is gone (`| head`): the run has nobody to work for.
            if writeln!(std::io::stdout(), "{}", visible(line)).is_err() {
                self.stop.end(Ending::OutputClosed);
            }
        }
    }

    fn info(&self, text: &str) {
        // Nothing to be done when nobody reads it.
        let _ = writeln!(std::io::stderr(), "· {}", visible(text));
    }

    fn thought(&self, text: &str) {
        let text = console::style(visible(text)).for_stderr().dim();
        let _ = writeln!(std::io::stderr(), "{text}");
    }
}

/// Who answers the questions of a run.
fn approver_for(settings: &Settings, lines: &SharedLines, stop: &Stop) -> Arc<dyn Approver> {
    if settings.permissions.auto_approve {
        Arc::new(AutoApprove)
    } else if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        Arc::new(Terminal::with_lines(
            Arc::clone(lines),
            std::io::stderr(),
            stop.clone(),
        ))
    } else {
        Arc::new(Decline)
    }
}

/// Where typed lines come from: a chat at a terminal edits them and keeps a history.
fn lines_for(chatting: bool, home: Option<&std::path::Path>) -> SharedLines {
    if chatting && std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        let history = Sessions::locate(&ProcessEnv, home)
            .ok()
            .map(|sessions| sessions.history_path());
        match EditedLines::new(history.as_deref()) {
            Ok(editor) => return Arc::new(std::sync::Mutex::new(Box::new(editor))),
            Err(error) => eprintln!("sendril: no line editing: {error}"),
        }
    }
    stdin_lines()
}

/// What to do with the model: one task, or a chat.
enum Mode {
    Run,
    Chat { resume: Option<Option<String>> },
}

async fn run(args: RunArgs, mode: Mode) -> Result<Exit, CliError> {
    if args.json && matches!(mode, Mode::Chat { .. }) {
        return Err(CliError::ChatJson);
    }
    let env = ProcessEnv;
    let home = dirs::home_dir();
    let path = config::config_path(&env, home.as_deref());
    let stop = Stop::default();
    let console = Arc::new(StdConsole {
        json: args.json,
        stop: stop.clone(),
    });
    let files = Files {
        trajectory: args.trajectory.as_deref(),
        atif: args.atif.as_deref(),
    };
    report::check_files(&files)?;
    // A first run that names no endpoint looks for the local servers and writes what it finds.
    if let Some(path) = &path
        && !path.exists()
        && args.base_url.is_none()
        && env.get(vars::BASE_URL).is_none()
    {
        console.info("no config file yet: asking the local model servers");
        let transport = ReqwestLlmProbeTransport::new();
        for line in refresh::refresh(path, &env, &transport).await?.lines {
            console.info(&line);
        }
    }
    let file = match &path {
        Some(path) => ConfigFile::load(path)?,
        None => ConfigFile::default(),
    };
    let mut flags = args.model_flags();
    let settings = config::resolve(&flags, &env, &file)?;
    let chatting = matches!(mode, Mode::Chat { .. });
    let _terminal = chatting.then(input::Terminal::kept);
    // A time limit is for a run nobody watches. It covers what comes before the model too.
    let _watch = stop::watch(&stop, settings.timeout.filter(|_| !chatting));
    let stopped = || CliError::Stopped(stop.reason());
    // A path the config file names is relative to that file; a flag's to where we are.
    let listed_in = settings
        .mcp
        .as_ref()
        .map(|listed| match (&args.mcp, &path) {
            (None, Some(config)) => config.parent().unwrap_or(config).join(listed),
            _ => listed.clone(),
        });
    let servers = match &listed_in {
        Some(path) => {
            let listed = mcp::load(path, &args.workspace, &env)?;
            let servers = stop
                .unless(Servers::connect(listed))
                .await
                .ok_or_else(stopped)?;
            for line in &servers.report {
                console.info(line);
            }
            Some(servers)
        }
        None => None,
    };
    let lines = lines_for(chatting, dirs::home_dir().as_deref());
    let mut chat = None;
    // One for the whole chat, so that a report waiting at `/team` still arrives.
    let tasks = chatting.then(|| Arc::new(Background::default()));
    let mut task = args.task.clone().unwrap_or_default();
    let resume = match mode {
        Mode::Run => {
            if let Some(input) = stop.unless(piped::read_piped()).await.ok_or_else(stopped)? {
                eprintln!("· with {} bytes from standard input", input.len());
                task = piped::with_input(&task, &input);
            }
            None
        }
        Mode::Chat { resume } => {
            if let Some(name) = &args.agent {
                return Err(CliError::Agent {
                    name: name.clone(),
                    reason: "--agent is for `sendril run`; in a chat, type /NAME".to_owned(),
                });
            }
            Some(resume)
        }
    };
    // What was recorded before a `/team`: each team's conversation is a run of its own.
    let mut recorded: Option<Trajectory> = None;
    let outcome = loop {
        let settings = config::resolve(&flags, &env, &file)?;
        if !settings.from_file.is_empty() {
            console.info(&format!(
                "allowed by the config file: {}",
                settings.from_file.join(", ")
            ));
        }
        let team = match &settings.team {
            Some(name) => Some(team::resolve(&file, name, &env)?),
            None => None,
        };
        let key = config::api_key(&settings, &env)?;
        let request = endpoint::request(&settings, key.as_deref())?;
        let background = tasks.clone();
        let approver = approver_for(&settings, &lines, &stop);
        let record = team.as_ref().map(team::Team::record);
        let services = Services {
            transport: ReqwestLlmProbeTransport::new(),
            request,
            calling: if settings.native_tools {
                ToolCalling::Native
            } else {
                ToolCalling::Text
            },
            approver: Arc::clone(&approver),
            stop: stop.clone(),
            console: console.clone(),
            home: home.clone(),
            sources: servers.as_ref().map(|servers| Arc::clone(&servers.sources)),
            web: settings
                .permissions
                .web
                .then(|| Arc::new(PublicWeb) as Arc<dyn WebAccess>),
            search: match settings
                .search_url
                .as_deref()
                .filter(|_| settings.permissions.web)
            {
                Some(url) => Some(Arc::new(Searxng::new(url)?) as Arc<dyn WebSearch>),
                None => None,
            },
            team,
            background: background.clone(),
        };
        if settings.key_withheld {
            console.info(
                "no API key is sent: the key of the config file is for another server; \
                 --api-key-env names one for this server",
            );
        }
        let mut options = args.run_options(&settings, &file);
        // Windows has no program that sandboxes another: this one does it itself.
        if cfg!(windows)
            && let Ok(program) = std::env::current_exe()
        {
            options.mechanism = Some(Mechanism::AppContainer(program));
        }
        let (Some(resume), Some(background)) = (&resume, background) else {
            break session::run(&options, services, &task, &settings.model).await;
        };
        if chat.is_none() {
            chat = Some(chat_for(
                &args,
                resume.clone(),
                &settings.model,
                home.as_deref(),
                Arc::clone(&lines),
            )?);
        }
        let Some(chat) = &mut chat else {
            return Err(CliError::EmptyTask);
        };
        chat.run_with(
            settings.model.clone(),
            record,
            file.teams.keys().cloned().collect(),
            background,
            approver,
        );
        let outcome = session::converse(&options, services, chat, &settings.model).await;
        let Some(name) = chat.take_switch() else {
            break outcome;
        };
        if let Ok(part) = outcome {
            recorded = Some(joined(recorded.take(), part.trajectory));
        }
        let mut wanted = flags.clone();
        wanted.team = Some(name.clone());
        // The team's lead takes over from a profile or model named for the one before.
        wanted.profile = None;
        wanted.model = None;
        match config::resolve(&wanted, &env, &file).and_then(|_| team::resolve(&file, &name, &env))
        {
            Ok(_) => flags = wanted,
            Err(error) => eprintln!("sendril: {error}"),
        }
    };
    if let Some(servers) = servers {
        servers.shutdown().await;
    }
    // A chat left before its first message is no error.
    if chatting && matches!(outcome, Err(CliError::EmptyTask)) {
        return Ok(recorded.map_or(Exit::Answered, |recorded| {
            write_recorded(&recorded, &files, Exit::Answered)
        }));
    }
    let outcome = outcome?;
    // The report first: what the run did must be known whatever happens to the files.
    if args.json {
        match serde_json::to_string(&outcome.report) {
            Ok(json) => {
                let _ = writeln!(std::io::stdout(), "{json}");
            }
            Err(error) => eprintln!("sendril: the report cannot be written: {error}"),
        }
    } else if let Some(error) = &outcome.report.error
        && !chatting
    {
        eprintln!("sendril: {error}");
    }
    let recorded = joined(recorded, outcome.trajectory);
    Ok(write_recorded(&recorded, &files, outcome.exit))
}

/// `part`, after what was recorded `before` it.
fn joined(before: Option<Trajectory>, part: Trajectory) -> Trajectory {
    match before {
        Some(before) => before.joined(part),
        None => part,
    }
}

/// Writes the files the flags ask for; the exit is `exit` unless one cannot be written.
fn write_recorded(recorded: &Trajectory, files: &Files<'_>, exit: Exit) -> Exit {
    let unwritten = report::write_files(recorded, files);
    for error in &unwritten {
        eprintln!("sendril: {error}");
    }
    unwritten.first().map_or(exit, CliError::exit)
}

/// The chat to hold: a new session, or the one asked for.
fn chat_for(
    args: &RunArgs,
    resume: Option<Option<String>>,
    model: &str,
    home: Option<&std::path::Path>,
    lines: SharedLines,
) -> Result<Chat, CliError> {
    let sessions = Sessions::locate(&ProcessEnv, home)?;
    let workspace = args
        .workspace
        .canonicalize()
        .map_err(|error| CliError::Workspace {
            path: args.workspace.clone(),
            reason: error.to_string(),
        })?;
    let session = match resume {
        Some(id) => sessions.resume(id.as_deref(), &workspace)?,
        None => Session::new(&workspace, model),
    };
    Ok(Chat::new(
        sessions,
        session,
        model.to_owned(),
        args.task.clone(),
        lines,
    ))
}

/// `sendril sessions`.
fn list_sessions() -> ExitCode {
    match Sessions::locate(&ProcessEnv, dirs::home_dir().as_deref()) {
        Ok(sessions) => {
            for session in sessions.list() {
                println!(
                    "{}  {}  {}",
                    session.id,
                    session.workspace.display(),
                    session.title
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("sendril: {error}");
            CliError::from(error).exit().into()
        }
    }
}

/// `sendril config ...`.
async fn configure(command: ConfigCommand) -> ExitCode {
    let env = ProcessEnv;
    let done = async {
        let path = config::config_path(&env, dirs::home_dir().as_deref())
            .ok_or(error::ConfigError::NoConfigPath)?;
        match command {
            ConfigCommand::Path => println!("{}", path.display()),
            ConfigCommand::Refresh => {
                let transport = ReqwestLlmProbeTransport::new();
                let refreshed = refresh::refresh(&path, &env, &transport).await?;
                for line in &refreshed.lines {
                    println!("{line}");
                }
                if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
                    refresh::choose(&path, &refreshed.found, &console::Term::stdout())?;
                }
            }
        }
        Ok::<_, CliError>(())
    };
    match done.await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sendril: {error}");
            error.exit().into()
        }
    }
}

/// `sendril team ...`.
async fn teams(command: TeamCommand) -> ExitCode {
    let env = ProcessEnv;
    let done = async {
        let path = config::config_path(&env, dirs::home_dir().as_deref())
            .ok_or(error::ConfigError::NoConfigPath)?;
        let file = ConfigFile::load(&path)?;
        match command {
            TeamCommand::List => {
                for (name, table) in &file.teams {
                    let members: Vec<&str> = table.members.keys().map(String::as_str).collect();
                    println!(
                        "{name}  lead {}  members {}",
                        table.lead,
                        members.join(", ")
                    );
                }
            }
            TeamCommand::Show { name } => {
                for line in team::resolve(&file, &name, &env)?.record().lines() {
                    println!("{line}");
                }
            }
            TeamCommand::Check { name } => {
                let team = team::resolve(&file, &name, &env)?;
                let (lines, all) = team::check(&team, &ReqwestLlmProbeTransport::new()).await;
                for line in lines {
                    println!("{line}");
                }
                if !all {
                    return Ok(Exit::Endpoint);
                }
            }
        }
        Ok::<_, CliError>(Exit::Answered)
    };
    match done.await {
        Ok(exit) => exit.into(),
        Err(error) => {
            eprintln!("sendril: {error}");
            error.exit().into()
        }
    }
}

fn main() -> ExitCode {
    // Started as the Windows sandbox's helper: set it up and run the command, nothing else.
    if let Some(code) = sendril_agent::os_sandbox::run_helper(std::env::args_os()) {
        return ExitCode::from(code);
    }
    command()
}

#[tokio::main]
async fn command() -> ExitCode {
    let (args, mode) = match Cli::parse().command {
        Command::Run(args) => (*args, Mode::Run),
        Command::Chat(chat) => {
            let resume = match (chat.resume, chat.resume_latest) {
                (Some(id), _) => Some(Some(id)),
                (None, true) => Some(None),
                (None, false) => None,
            };
            (chat.run, Mode::Chat { resume })
        }
        Command::Sessions => return list_sessions(),
        Command::Config(command) => return configure(command).await,
        Command::Team(command) => return teams(command).await,
    };
    let json = args.json;
    match run(args, mode).await {
        Ok(exit) => exit.into(),
        Err(error) => {
            if json {
                let report = report::RunReport {
                    error: Some(error.to_string()),
                    ..report::RunReport::default()
                };
                if let Ok(text) = serde_json::to_string(&report) {
                    println!("{text}");
                }
            }
            eprintln!("sendril: {error}");
            error.exit().into()
        }
    }
}
