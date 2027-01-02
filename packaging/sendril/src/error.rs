//! What can go wrong before, during and after a run, and the exit code each ends in.

use std::path::PathBuf;
use std::process::ExitCode;

use thiserror::Error;

use crate::model::ModelError;
use crate::sessions::SessionError;

/// A failure `main` reports.
#[derive(Debug, Error)]
pub enum CliError {
    /// The settings are missing or wrong: exit code 2.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The working folder cannot be used: exit code 2.
    #[error("the workspace {path} cannot be used: {reason}")]
    Workspace {
        /// The folder as given.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// A file the run was asked to write cannot be written: exit code 2.
    #[error("cannot write {path}: {source}")]
    Output {
        /// The file.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
    /// `--allow-exec` was given on a computer without a command sandbox, and not `--unsandboxed`:
    /// exit code 2.
    #[error(
        "--allow-exec needs a command sandbox and this computer has none ({reason}). Install one, \
         or give --unsandboxed to run commands with your own rights"
    )]
    NoSandbox {
        /// Why there is none.
        reason: &'static str,
    },
    /// `--plan` without anything a plan could change: exit code 2.
    #[error("--plan needs --allow-edits or --allow-exec: without them there is nothing to plan")]
    PlanWithoutChanges,
    /// The task is empty: exit code 2.
    #[error("the task is empty; give it as the argument of `sendril run`, or pipe it in")]
    EmptyTask,
    /// `--agent` cannot be used: exit code 2.
    #[error("agent {name}: {reason}")]
    Agent {
        /// The agent asked for.
        name: String,
        /// Why not.
        reason: String,
    },
    /// A saved chat cannot be used: exit code 2.
    #[error(transparent)]
    Session(#[from] SessionError),
    /// `--json` reports one run, not a conversation: exit code 2.
    #[error("sendril chat prints as it goes; --json is for run")]
    ChatJson,
    /// The run was stopped before its task reached the model: exit code 1.
    #[error("{0}")]
    Stopped(String),
    /// The model endpoint failed: exit code 3.
    #[error("the model endpoint failed: {0}")]
    Model(#[from] ModelError),
}

/// Why the settings cannot be resolved.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    /// A setting that acts on another one that is off.
    #[error("{setting} needs {needs}")]
    Needs {
        /// What was asked.
        setting: &'static str,
        /// What it needs.
        needs: &'static str,
    },
    /// A protocol name `sendril` does not know.
    #[error("{name} is {value:?}; use openai, responses, anthropic, gemini or ollama")]
    BadProtocol {
        /// The variable.
        name: &'static str,
        /// Its value.
        value: String,
    },
    /// The config file cannot be written.
    #[error("cannot write {path}: {message}")]
    Unwritable {
        /// The file.
        path: String,
        /// What the system said.
        message: String,
    },
    /// There is no home folder to keep a config file in.
    #[error("no place for a config file; set SENDRIL_CONFIG")]
    NoConfigPath,
    /// The config file exists but is not valid TOML of the expected shape.
    #[error("{path}: {message}")]
    Invalid {
        /// The file.
        path: String,
        /// What the parser said.
        message: String,
    },
    /// The config file cannot be read.
    #[error("cannot read {path}: {message}")]
    Unreadable {
        /// The file.
        path: String,
        /// What the system said.
        message: String,
    },
    /// A setting nothing provided.
    #[error("no {setting}: give {hint}")]
    Missing {
        /// What is missing.
        setting: &'static str,
        /// How to give it.
        hint: &'static str,
    },
    /// `--profile` named a table the file does not have.
    #[error("no profile {name:?} in the config file (it has: {known})")]
    UnknownProfile {
        /// The name asked for.
        name: String,
        /// The names there are.
        known: String,
    },
    /// `--team` named a table the file does not have.
    #[error("no team {name:?} in the config file (it has: {known})")]
    UnknownTeam {
        /// The name asked for.
        name: String,
        /// The names there are.
        known: String,
    },
    /// A team that cannot run as written.
    #[error("team {team}: {reason}")]
    Team {
        /// The team.
        team: String,
        /// What is wrong.
        reason: String,
    },
    /// The base URL is not an http(s) URL.
    #[error("the base URL {0:?} is not an http:// or https:// address")]
    BadUrl(String),
    /// A `${NAME}` of the MCP file names a variable that is not set.
    #[error("the environment variable {0} is not set")]
    NoVariable(String),
    /// The environment variable named for the key is unset or empty.
    #[error("the environment variable {0} holds no API key")]
    NoKey(String),
    /// The file named for the key gives none.
    #[error("the key file {}: {reason}", path.display())]
    KeyFile {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: &'static str,
    },
    /// A value of `SENDRIL_NATIVE_TOOLS` that is not a boolean.
    #[error("{name} must be true or false, not {value:?}")]
    BadBool {
        /// The variable.
        name: &'static str,
        /// What it held.
        value: String,
    },
    /// A number setting (`SENDRIL_CONTEXT_WINDOW`) that is not a whole number.
    #[error("{name} must be a whole number of tokens, not {value:?}")]
    BadNumber {
        /// The variable.
        name: &'static str,
        /// What it held.
        value: String,
    },
    /// A context window too small to hold even the instructions.
    #[error("a context window of {tokens} tokens is too small (at least {least})")]
    WindowTooSmall {
        /// What was given.
        tokens: u64,
        /// The least accepted.
        least: u64,
    },
}

/// How a run ended, as the process reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// The model answered.
    Answered,
    /// The turn ended without an answer (a limit, a loop, a stop, nothing said).
    Unfinished,
    /// The request was wrong.
    Usage,
    /// The endpoint failed.
    Endpoint,
}

impl Exit {
    /// The exit code the process ends with.
    pub fn code(self) -> u8 {
        match self {
            Self::Answered => 0,
            Self::Unfinished => 1,
            Self::Usage => 2,
            Self::Endpoint => 3,
        }
    }
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        Self::from(exit.code())
    }
}

impl CliError {
    /// The exit that reports this error.
    pub fn exit(&self) -> Exit {
        match self {
            Self::Model(_) => Exit::Endpoint,
            Self::Stopped(_) => Exit::Unfinished,
            _ => Exit::Usage,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_failure_has_its_own_exit_code() {
        assert_eq!(Exit::Answered.code(), 0);
        assert_eq!(Exit::Unfinished.code(), 1);
        assert_eq!(CliError::EmptyTask.exit(), Exit::Usage);
        assert_eq!(CliError::Model(ModelError::Rejected).exit(), Exit::Endpoint);
    }
}
