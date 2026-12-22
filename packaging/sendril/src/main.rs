//! `sendril`: a command-line coding agent on the `sendril-agent` harness.
//!
//! `sendril run "<task>"` asks a model, through any OpenAI-compatible endpoint, to do one task in
//! a folder. It is read-only unless told otherwise; see `sendril --help` for the safety model.

mod approval;
mod changes;
mod cli;
mod commands;
mod config;
mod endpoint;
mod error;
mod files;
mod mcp;
mod model;
mod refresh;
mod report;
mod session;
mod subagents;
#[cfg(test)]
mod testing;
mod web;
mod window;
mod workspace;

use std::io::IsTerminal as _;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser as _;
use sendril_agent::{ToolCalling, WebAccess, WebSearch};
use sendril_llm::ReqwestLlmProbeTransport;

use crate::approval::{Approver, AutoApprove, Decline, Terminal};
use crate::cli::{Cli, Command, ConfigCommand, RunArgs};
use crate::config::{ConfigFile, Environment as _, ProcessEnv, Settings, vars};
use crate::error::{CliError, Exit};
use crate::mcp::Servers;
use crate::report::Files;
use crate::session::{Console, Services};
use crate::web::{PublicWeb, Searxng};

/// Prints the answer on stdout and everything else on stderr.
struct StdConsole {
    json: bool,
}

impl Console for StdConsole {
    fn answer(&self, line: &str) {
        if !self.json {
            println!("{line}");
        }
    }

    fn info(&self, text: &str) {
        eprintln!("· {text}");
    }
}

/// Who answers the questions of a run.
fn approver_for(settings: &Settings) -> Arc<dyn Approver> {
    if settings.permissions.auto_approve {
        Arc::new(AutoApprove)
    } else if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
        Arc::new(Terminal::stdio())
    } else {
        Arc::new(Decline)
    }
}

async fn run(args: RunArgs) -> Result<Exit, CliError> {
    let env = ProcessEnv;
    let home = dirs::home_dir();
    let path = config::config_path(&env, home.as_deref());
    let console = Arc::new(StdConsole { json: args.json });
    // A first run that names no endpoint looks for the local servers and writes what it finds.
    if let Some(path) = &path
        && !path.exists()
        && args.base_url.is_none()
        && env.get(vars::BASE_URL).is_none()
    {
        console.info("no config file yet: asking the local model servers");
        let transport = ReqwestLlmProbeTransport::new();
        for line in refresh::refresh(path, &env, &transport).await? {
            console.info(&line);
        }
    }
    let file = match &path {
        Some(path) => ConfigFile::load(path)?,
        None => ConfigFile::default(),
    };
    let settings = config::resolve(&args.model_flags(), &env, &file)?;
    if !settings.from_file.is_empty() {
        console.info(&format!(
            "allowed by the config file: {}",
            settings.from_file.join(", ")
        ));
    }
    let key = config::api_key(&settings, &env)?;
    let request = endpoint::request(&settings, key.as_deref())?;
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
            let servers = Servers::connect(listed).await;
            for line in &servers.report {
                console.info(line);
            }
            Some(servers)
        }
        None => None,
    };
    let services = Services {
        transport: ReqwestLlmProbeTransport::new(),
        request,
        calling: if settings.native_tools {
            ToolCalling::Native
        } else {
            ToolCalling::Text
        },
        approver: approver_for(&settings),
        console: console.clone(),
        home,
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
    };
    let options = args.run_options(&settings);
    let outcome = session::run(&options, services, &args.task, &settings.model).await;
    if let Some(servers) = servers {
        servers.shutdown().await;
    }
    let outcome = outcome?;
    report::write_files(
        &outcome,
        &Files {
            trajectory: args.trajectory.as_deref(),
            atif: args.atif.as_deref(),
        },
    )?;
    if args.json {
        match serde_json::to_string(&outcome.report) {
            Ok(json) => println!("{json}"),
            Err(error) => eprintln!("sendril: the report cannot be written: {error}"),
        }
    } else if let Some(error) = &outcome.report.error {
        eprintln!("sendril: {error}");
    }
    Ok(outcome.exit)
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
                for line in refresh::refresh(&path, &env, &transport).await? {
                    println!("{line}");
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

#[tokio::main]
async fn main() -> ExitCode {
    let args = match Cli::parse().command {
        Command::Run(args) => *args,
        Command::Config(command) => return configure(command).await,
    };
    let json = args.json;
    match run(args).await {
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
