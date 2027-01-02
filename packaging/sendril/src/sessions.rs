//! Saved conversations of `sendril chat`: one JSON file each in the state folder, written after
//! every turn so that a chat can be resumed.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sendril_agent::Message;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::Environment;
use crate::team::TeamRecord;

/// Overrides the folder sessions are kept in.
pub const STATE_VAR: &str = "SENDRIL_STATE";
/// The format written now.
const VERSION: u32 = 1;
/// Longest title, in characters.
const TITLE_CHARS: usize = 60;

/// Why a session cannot be kept or read.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SessionError {
    /// There is no folder to keep sessions in.
    #[error("no place for sessions; set SENDRIL_STATE")]
    NoFolder,
    /// No session has this id.
    #[error("no session {0:?}; `sendril sessions` lists them")]
    Unknown(String),
    /// Nothing was saved for this workspace.
    #[error("there is no saved session for this workspace; `sendril sessions` lists them")]
    Nothing,
    /// The session belongs to another folder, which the agent would then work in unasked.
    #[error("that session was about {0}; give it as --workspace to resume it")]
    OtherWorkspace(String),
    /// The file cannot be read or written.
    #[error("{path}: {message}")]
    File {
        /// The file.
        path: String,
        /// What went wrong.
        message: String,
    },
}

/// One saved conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    version: u32,
    /// Names the file.
    pub id: String,
    /// The folder the conversation was about.
    pub workspace: PathBuf,
    /// The model last asked.
    pub model: String,
    /// Seconds since 1970 of the last turn.
    pub updated: u64,
    /// The start of the first message.
    pub title: String,
    /// The conversation.
    pub messages: Vec<Message>,
    /// How often it was written: another number in the file than here means that another chat goes
    /// on with the same session.
    #[serde(default)]
    revision: u64,
    /// The team it was held with, as it was resolved (no keys).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<TeamRecord>,
}

fn now() -> std::time::Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn new_id() -> String {
    format!("{}-{}", now().as_millis(), std::process::id())
}

/// Where a session was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    /// In its own file.
    Here,
    /// In a new file under a new id, because another chat had written to its own.
    Apart,
}

impl Session {
    /// An empty conversation about `workspace`.
    pub fn new(workspace: &Path, model: &str) -> Self {
        Self {
            version: VERSION,
            id: new_id(),
            workspace: workspace.to_path_buf(),
            model: model.to_owned(),
            updated: now().as_secs(),
            title: String::new(),
            messages: Vec::new(),
            revision: 0,
            team: None,
        }
    }

    /// Takes over the conversation after a turn.
    pub fn record(&mut self, messages: &[Message], model: &str) {
        self.messages = messages.to_vec();
        model.clone_into(&mut self.model);
        self.updated = now().as_secs();
        if self.title.is_empty() {
            let first = messages.iter().find_map(|message| match message {
                Message::User(text) => Some(text.as_str()),
                _ => None,
            });
            self.title = first
                .and_then(|text| text.lines().next())
                .unwrap_or_default()
                .chars()
                .take(TITLE_CHARS)
                .collect();
        }
    }
}

/// The folder of the saved sessions.
#[derive(Debug, Clone)]
pub struct Sessions(PathBuf);

impl Sessions {
    /// `SENDRIL_STATE`, else `$XDG_STATE_HOME/sendril/sessions`, else
    /// `~/.local/state/sendril/sessions` (the local data folder on Windows).
    pub fn locate(env: &dyn Environment, home: Option<&Path>) -> Result<Self, SessionError> {
        if let Some(folder) = env.get(STATE_VAR) {
            return Ok(Self(PathBuf::from(folder)));
        }
        let base = if cfg!(windows) {
            dirs::data_local_dir()
        } else {
            env.get("XDG_STATE_HOME")
                .map(PathBuf::from)
                .or_else(|| home.map(|home| home.join(".local").join("state")))
        };
        base.map(|base| Self(base.join("sendril").join("sessions")))
            .ok_or(SessionError::NoFolder)
    }

    /// The folder of the sub-agents' worktrees: beside the sessions, where no sandboxed command
    /// writes, unlike the temp folder.
    pub fn worktrees(&self) -> PathBuf {
        self.0.with_file_name("worktrees")
    }

    /// The file of the typed messages, beside the sessions.
    pub fn history_path(&self) -> PathBuf {
        self.0.join("history")
    }

    fn path(&self, id: &str) -> Result<PathBuf, SessionError> {
        // An id is what `Session::new` makes; anything else could name another file.
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit() || c == '-') {
            return Err(SessionError::Unknown(id.to_owned()));
        }
        Ok(self.0.join(format!("{id}.json")))
    }

    /// How often the session in the file at `path` was written; `None` without a readable file.
    fn written(path: &Path) -> Option<u64> {
        #[derive(Deserialize)]
        struct Written {
            #[serde(default)]
            revision: u64,
        }
        let text = fs::read(path).ok()?;
        let written: Written = serde_json::from_slice(&text).ok()?;
        Some(written.revision)
    }

    /// Writes `session`, readable by the person only, replacing what was there in one step. What
    /// another chat wrote there since is left alone: the session then goes on under a new id.
    pub fn save(&self, session: &mut Session) -> Result<Saved, SessionError> {
        let mut path = self.path(&session.id)?;
        let mut saved = Saved::Here;
        if Self::written(&path).is_some_and(|written| written != session.revision) {
            session.id = new_id();
            path = self.path(&session.id)?;
            saved = Saved::Apart;
        }
        session.revision += 1;
        let failed = |message: String| SessionError::File {
            path: path.display().to_string(),
            message,
        };
        let text = serde_json::to_vec(session).map_err(|error| failed(error.to_string()))?;
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(&self.0)?;
            let partial = path.with_extension("part");
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                options.mode(0o600);
            }
            options.open(&partial)?.write_all(&text)?;
            fs::rename(&partial, &path)
        };
        write().map_err(|error| failed(error.to_string()))?;
        Ok(saved)
    }

    /// The session called `id`.
    pub fn load(&self, id: &str) -> Result<Session, SessionError> {
        let path = self.path(id)?;
        let text = fs::read(&path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => SessionError::Unknown(id.to_owned()),
            _ => SessionError::File {
                path: path.display().to_string(),
                message: error.to_string(),
            },
        })?;
        let session: Session =
            serde_json::from_slice(&text).map_err(|error| SessionError::File {
                path: path.display().to_string(),
                message: error.to_string(),
            })?;
        if session.version != VERSION {
            return Err(SessionError::File {
                path: path.display().to_string(),
                message: "written by another version of sendril".to_owned(),
            });
        }
        Ok(session)
    }

    /// Every readable session, the latest first.
    pub fn list(&self) -> Vec<Session> {
        let mut all: Vec<Session> = fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                self.load(name.strip_suffix(".json")?).ok()
            })
            .collect();
        all.sort_by(|a, b| (b.updated, &b.id).cmp(&(a.updated, &a.id)));
        all
    }

    /// The session to go on with in `workspace`: the one called `id`, else the latest there.
    pub fn resume(&self, id: Option<&str>, workspace: &Path) -> Result<Session, SessionError> {
        match id {
            Some(id) => {
                let session = self.load(id)?;
                if session.workspace != workspace {
                    return Err(SessionError::OtherWorkspace(
                        session.workspace.display().to_string(),
                    ));
                }
                Ok(session)
            }
            None => self
                .list()
                .into_iter()
                .find(|session| session.workspace == workspace)
                .ok_or(SessionError::Nothing),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_saved_found_again_and_kept_to_its_workspace() {
        let folder = tempfile::tempdir().expect("tempdir");
        let sessions = Sessions(folder.path().join("s"));
        let (here, there) = (folder.path().join("a"), folder.path().join("b"));
        assert_eq!(sessions.resume(None, &here), Err(SessionError::Nothing));
        let mut session = Session::new(&here, "m");
        session.record(&[Message::User("first line\nsecond".to_owned())], "m2");
        assert_eq!(sessions.save(&mut session), Ok(Saved::Here));
        assert_eq!(session.title, "first line");
        assert_eq!(sessions.resume(None, &here), Ok(session.clone()));
        assert_eq!(
            sessions.resume(Some(&session.id), &here),
            Ok(session.clone())
        );
        assert!(matches!(
            sessions.resume(Some(&session.id), &there),
            Err(SessionError::OtherWorkspace(_))
        ));
        assert!(matches!(
            sessions.load("../secret"),
            Err(SessionError::Unknown(_))
        ));
        assert!(matches!(
            sessions.load("1-2"),
            Err(SessionError::Unknown(_))
        ));
    }

    #[test]
    fn two_chats_on_one_session_keep_both_conversations() {
        let folder = tempfile::tempdir().expect("tempdir");
        let sessions = Sessions(folder.path().to_path_buf());
        let mut first = Session::new(folder.path(), "m");
        // As if made a while ago: an id is unique to the millisecond.
        first.id = "1-1".to_owned();
        assert_eq!(sessions.save(&mut first), Ok(Saved::Here));
        let mut second = sessions.load(&first.id).expect("loaded");
        first.record(&[Message::User("one".into())], "m");
        second.record(&[Message::User("two".into())], "m");
        assert_eq!(sessions.save(&mut first), Ok(Saved::Here));
        assert_eq!(sessions.save(&mut second), Ok(Saved::Apart));
        assert_eq!(sessions.save(&mut second), Ok(Saved::Here));
        assert_eq!(
            sessions.load("1-1").expect("first").messages,
            first.messages
        );
        assert_eq!(
            sessions.load(&second.id).expect("second").messages,
            second.messages
        );
    }
}
