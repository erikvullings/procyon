//! The conversation ledger (task 0401): everything the agents remember about one conversation or
//! terminal session between requests, in one injected object instead of process-wide maps —
//! the todo list and plan (task 0396), the checkpoints a rewind restores (0397), the provider's
//! count of the prompt (0398) and the tools an invoked agent limits the next turn to (0400).
//!
//! Every entry is addressed by the conversation's or session's id. The service owns one ledger
//! and hands it to each request through [`AgentTooling`](super::AgentTooling); a test makes its
//! own, so no case shares state with another.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use sendril_agent::PlanBoard;
use sendril_agent::checkpoint::{Checkpoint, CheckpointLog};

/// Most entries kept per kind; the oldest requested go first, since a conversation that no one
/// asks in any more needs none.
const MAX_ENTRIES: usize = 256;

/// Checkpoints older than this are deleted when the directory is set.
const CHECKPOINT_RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Extensions of a conversation's files; keys cannot hold a dot, so they never collide.
const CHECKPOINT_FILE: &str = "json";
const LOADED_TOOLS_FILE: &str = "tools.json";

/// Writes `text` to a sibling and renames it over `path`.
fn write_replacing(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

struct Keyed<T> {
    by_key: HashMap<String, Arc<T>>,
    order: Vec<String>,
}

impl<T> Default for Keyed<T> {
    fn default() -> Self {
        Self {
            by_key: HashMap::new(),
            order: Vec::new(),
        }
    }
}

impl<T> Keyed<T> {
    fn get(&mut self, key: &str, make: impl FnOnce() -> T) -> Arc<T> {
        self.order.retain(|known| known != key);
        self.order.push(key.to_owned());
        if let Some(found) = self.by_key.get(key) {
            return Arc::clone(found);
        }
        let made = Arc::new(make());
        self.by_key.insert(key.to_owned(), Arc::clone(&made));
        while self.order.len() > MAX_ENTRIES {
            let oldest = self.order.remove(0);
            self.by_key.remove(&oldest);
        }
        made
    }

    fn remove(&mut self, key: &str) {
        self.order.retain(|known| known != key);
        self.by_key.remove(key);
    }
}

fn locked<T>(cell: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    cell.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the agents remember about each conversation and terminal session.
#[derive(Default)]
pub(crate) struct ConversationLedger {
    boards: Mutex<Keyed<PlanBoard>>,
    logs: Mutex<Keyed<CheckpointLog>>,
    counts: Mutex<Keyed<AtomicU64>>,
    /// The source tools a conversation loaded with `load_tools` (task 0470), saved beside its
    /// checkpoints.
    loaded: Mutex<Keyed<sendril_agent::LoadedTools>>,
    limits: Mutex<HashMap<String, Vec<String>>>,
    /// Where checkpoints are saved; without it they stay in memory, as in tests.
    checkpoint_directory: Option<PathBuf>,
}

impl ConversationLedger {
    /// The source tools loaded in conversation `key`; they stay in its prompt. The first use
    /// resumes what was saved for `key`.
    pub(crate) fn loaded_tools(&self, key: &str) -> sendril_agent::LoadedTools {
        sendril_agent::LoadedTools::clone(&locked(&self.loaded).get(key, || {
            self.entry_file(key, LOADED_TOOLS_FILE)
                .and_then(|path| std::fs::read_to_string(path).ok())
                .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
                .map(sendril_agent::LoadedTools::with)
                .unwrap_or_default()
        }))
    }

    /// Saves the tools loaded in `key`; a conversation that loaded none leaves no file.
    pub(crate) fn save_loaded_tools(&self, key: &str) {
        let names = self.loaded_tools(key).names();
        if names.is_empty() {
            return;
        }
        let Some(path) = self.entry_file(key, LOADED_TOOLS_FILE) else {
            return;
        };
        if let Err(error) = write_replacing(&path, &serde_json::json!(names).to_string()) {
            tracing::warn!(%error, "the agent's loaded tools could not be saved");
        }
    }

    /// A ledger that keeps checkpoints in `directory` too, so a rewind still works after a
    /// restart. Files not touched for 30 days are removed.
    pub(crate) fn persisting_in(directory: PathBuf) -> Self {
        if let Ok(entries) = std::fs::read_dir(&directory) {
            for entry in entries.flatten() {
                let old = entry
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|modified| modified.elapsed().ok())
                    .is_some_and(|age| age > CHECKPOINT_RETENTION);
                if old {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        Self {
            checkpoint_directory: Some(directory),
            ..Self::default()
        }
    }

    /// The board of the conversation or session `key`, made on first use.
    pub(crate) fn plan_board(&self, key: &str) -> Arc<PlanBoard> {
        locked(&self.boards).get(key, PlanBoard::default)
    }

    /// The checkpoints of the conversation or session `key` (task 0397), made on first use; the
    /// first use resumes what was saved for `key`.
    pub(crate) fn checkpoint_log(&self, key: &str) -> Arc<CheckpointLog> {
        locked(&self.logs).get(key, || {
            self.entry_file(key, CHECKPOINT_FILE)
                .and_then(|path| std::fs::read_to_string(path).ok())
                .and_then(|json| CheckpointLog::from_json(&json))
                .unwrap_or_default()
        })
    }

    /// The turns of `key` that changed files, oldest first.
    pub(crate) fn changed_turns(&self, key: &str) -> Vec<Checkpoint> {
        self.checkpoint_log(key)
            .checkpoints()
            .into_iter()
            .filter(|checkpoint| !checkpoint.files.is_empty())
            .collect()
    }

    /// The file of `key` with `extension`, named so that no key can leave the directory.
    fn entry_file(&self, key: &str, extension: &str) -> Option<PathBuf> {
        let name: String = key
            .chars()
            .take(120)
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        if name.is_empty() {
            return None;
        }
        Some(
            self.checkpoint_directory
                .as_ref()?
                .join(format!("{name}.{extension}")),
        )
    }

    /// Saves the checkpoints of `key`; a log with no file changes leaves no file.
    pub(crate) fn save_checkpoints(&self, key: &str, log: &CheckpointLog) {
        let Some(path) = self.entry_file(key, CHECKPOINT_FILE) else {
            return;
        };
        if !log.has_changes() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Err(error) = write_replacing(&path, &log.to_json()) {
            tracing::warn!(%error, "the agent's checkpoints could not be saved");
        }
    }

    /// Forgets everything about `key`, in memory and on disk (the conversation was deleted).
    pub(crate) fn forget(&self, key: &str) {
        self.checkpoint_log(key).forget_from(0);
        for extension in [CHECKPOINT_FILE, LOADED_TOOLS_FILE] {
            if let Some(path) = self.entry_file(key, extension) {
                let _ = std::fs::remove_file(path);
            }
        }
        locked(&self.loaded).remove(key);
        locked(&self.limits).remove(key);
    }

    /// Limits the next turn of `key` to `tools` (what an invoked agent may call, task 0400); an
    /// empty list allows none.
    pub(crate) fn limit_tools_for_next_turn(&self, key: &str, tools: Vec<String>) {
        locked(&self.limits).insert(key.to_owned(), tools);
    }

    /// The limit set for `key`, once: the turn that takes it is the one it was set for.
    pub(crate) fn take_tool_limit(&self, key: &str) -> Option<Vec<String>> {
        locked(&self.limits).remove(key)
    }

    /// The size of the conversation `key` as the provider counted it on the last call (task
    /// 0398).
    pub(crate) fn prompt_tokens(&self, key: &str) -> Arc<AtomicU64> {
        locked(&self.counts).get(key, AtomicU64::default)
    }

    /// Whether the provider's count says the conversation `key` is too long for `window` tokens.
    pub(crate) fn outgrew_window(&self, key: &str, window: Option<u32>) -> bool {
        window.is_some_and(|window| {
            sendril_agent::needs_compaction_by_tokens(
                self.prompt_tokens(key).load(Ordering::Relaxed),
                u64::from(window),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoints_are_saved_and_resumed_after_a_restart() {
        let directory = tempfile::tempdir().unwrap();
        let ledger = ConversationLedger::persisting_in(directory.path().to_owned());
        let log = ledger.checkpoint_log("saved-chat");
        log.begin_turn("edit a");
        log.record(&sendril_agent::FileChange::between(
            "a.txt",
            Some("old"),
            "new",
        ));
        ledger.save_checkpoints("saved-chat", &log);
        let path = ledger.entry_file("saved-chat", CHECKPOINT_FILE).unwrap();
        assert!(path.starts_with(directory.path()) && path.exists());
        // A restart: a new ledger on the same directory resumes the log.
        let restarted = ConversationLedger::persisting_in(directory.path().to_owned());
        let resumed = restarted.checkpoint_log("saved-chat");
        assert_eq!(resumed.checkpoints(), log.checkpoints());
        assert_eq!(resumed.begin_turn("next"), 1, "turn numbers continue");
        // No change, no file; a key cannot name a path outside the directory.
        let quiet = CheckpointLog::new();
        quiet.begin_turn("just a question");
        ledger.save_checkpoints("quiet-chat", &quiet);
        assert!(
            !ledger
                .entry_file("quiet-chat", CHECKPOINT_FILE)
                .unwrap()
                .exists()
        );
        assert_eq!(
            ledger
                .entry_file("../../etc/passwd", CHECKPOINT_FILE)
                .unwrap()
                .parent()
                .unwrap(),
            directory.path()
        );
        ledger.forget("saved-chat");
        assert!(!path.exists());
    }

    #[test]
    fn loaded_tools_are_saved_resumed_after_a_restart_and_forgotten() {
        let directory = tempfile::tempdir().unwrap();
        let ledger = ConversationLedger::persisting_in(directory.path().to_owned());
        ledger.save_loaded_tools("chat");
        let path = ledger.entry_file("chat", LOADED_TOOLS_FILE).unwrap();
        assert!(!path.exists(), "nothing loaded, no file");
        // What `load_tools` does, through the handle the session holds.
        let handle = ledger.loaded_tools("chat");
        handle.load("srv__peek");
        ledger.save_loaded_tools("chat");
        let restarted = ConversationLedger::persisting_in(directory.path().to_owned());
        assert_eq!(restarted.loaded_tools("chat").names(), ["srv__peek"]);
        assert!(restarted.loaded_tools("other").names().is_empty());
        restarted.forget("chat");
        assert!(!path.exists());
        assert!(restarted.loaded_tools("chat").names().is_empty());
    }

    #[test]
    fn without_a_directory_checkpoints_stay_in_memory() {
        let ledger = ConversationLedger::default();
        let log = ledger.checkpoint_log("memory-chat");
        log.begin_turn("edit");
        log.record(&sendril_agent::FileChange::between(
            "a.txt",
            Some("old"),
            "new",
        ));
        ledger.save_checkpoints("memory-chat", &log);
        assert!(ledger.entry_file("memory-chat", CHECKPOINT_FILE).is_none());
        assert_eq!(ledger.changed_turns("memory-chat").len(), 1);
    }

    #[test]
    fn an_agents_tool_limit_applies_to_one_turn_only() {
        let ledger = ConversationLedger::default();
        assert_eq!(ledger.take_tool_limit("limit-a"), None);
        ledger.limit_tools_for_next_turn("limit-a", vec!["read_file".into()]);
        assert_eq!(
            ledger.take_tool_limit("limit-a"),
            Some(vec!["read_file".to_owned()])
        );
        assert_eq!(ledger.take_tool_limit("limit-a"), None, "taken once");
        ledger.limit_tools_for_next_turn("limit-b", vec!["grep".into()]);
        ledger.limit_tools_for_next_turn("limit-b", Vec::new());
        assert_eq!(
            ledger.take_tool_limit("limit-b"),
            Some(Vec::new()),
            "an empty list allows nothing"
        );
    }

    #[test]
    fn a_reported_prompt_size_marks_a_conversation_as_outgrowing_its_window() {
        let ledger = ConversationLedger::default();
        assert!(!ledger.outgrew_window("usage-a", Some(1000)));
        ledger
            .prompt_tokens("usage-a")
            .store(900, Ordering::Relaxed);
        assert!(ledger.outgrew_window("usage-a", Some(1000)));
        assert!(!ledger.outgrew_window("usage-a", None));
        assert!(!ledger.outgrew_window("usage-b", Some(1000)));
    }

    #[test]
    fn a_conversation_gets_the_same_board_every_time() {
        let ledger = ConversationLedger::default();
        ledger
            .plan_board("conversation-a")
            .set_todos(vec![sendril_agent::TodoItem {
                content: "x".into(),
                status: sendril_agent::TodoStatus::Pending,
            }]);
        assert_eq!(ledger.plan_board("conversation-a").todos().len(), 1);
        assert!(ledger.plan_board("conversation-b").todos().is_empty());
    }

    #[test]
    fn a_ledger_shares_nothing_with_another() {
        let (first, second) = (ConversationLedger::default(), ConversationLedger::default());
        first.checkpoint_log("c").begin_turn("question");
        first.limit_tools_for_next_turn("c", vec!["grep".into()]);
        assert!(second.checkpoint_log("c").checkpoints().is_empty());
        assert_eq!(second.take_tool_limit("c"), None);
    }

    #[test]
    fn forgetting_a_conversation_clears_its_checkpoints_and_tool_limit() {
        let ledger = ConversationLedger::default();
        ledger.checkpoint_log("gone").begin_turn("question");
        ledger.limit_tools_for_next_turn("gone", vec!["grep".into()]);
        ledger.forget("gone");
        assert!(ledger.checkpoint_log("gone").checkpoints().is_empty());
        assert_eq!(ledger.take_tool_limit("gone"), None);
    }
}
