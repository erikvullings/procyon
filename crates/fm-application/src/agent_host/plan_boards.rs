//! The todo list and approved plan of every conversation and terminal session (task 0396), kept
//! in memory between requests and handed to each request through the session.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use fm_agent::{CheckpointLog, PlanBoard};

/// Most entries kept per kind; the oldest requested go first, since a conversation that no one
/// asks in any more needs none.
const MAX_ENTRIES: usize = 256;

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
}

fn shared<T: Send + Sync + 'static>(
    cell: &'static OnceLock<Mutex<Keyed<T>>>,
    key: &str,
    make: impl FnOnce() -> T,
) -> Arc<T> {
    cell.get_or_init(|| Mutex::new(Keyed::default()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key, make)
}

/// The board of the conversation or session `key`, made on first use.
pub(crate) fn plan_board(key: &str) -> Arc<PlanBoard> {
    static BOARDS: OnceLock<Mutex<Keyed<PlanBoard>>> = OnceLock::new();
    shared(&BOARDS, key, PlanBoard::default)
}

/// The checkpoints of the conversation or session `key` (task 0397), made on first use.
///
/// The first use in a process resumes what was saved for `key` (see
/// [`persist_checkpoints_in`]).
pub(crate) fn checkpoint_log(key: &str) -> Arc<CheckpointLog> {
    static LOGS: OnceLock<Mutex<Keyed<CheckpointLog>>> = OnceLock::new();
    shared(&LOGS, key, || {
        checkpoint_file(key)
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|json| CheckpointLog::from_json(&json))
            .unwrap_or_default()
    })
}

/// Where checkpoints are saved, set once by the service (task 0397). Without it they stay in
/// memory, as in tests.
static CHECKPOINT_DIRECTORY: OnceLock<PathBuf> = OnceLock::new();

/// Checkpoints older than this are deleted when the directory is set.
const CHECKPOINT_RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Keeps the checkpoints of conversations and sessions in `directory`, so a rewind still works
/// after a restart. The first call wins; files not touched for 30 days are removed.
pub(crate) fn persist_checkpoints_in(directory: PathBuf) {
    if CHECKPOINT_DIRECTORY.set(directory.clone()).is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return;
    };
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

/// The file of `key`, named so that no key can leave the directory.
fn checkpoint_file(key: &str) -> Option<PathBuf> {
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
    (!name.is_empty()).then(|| {
        CHECKPOINT_DIRECTORY
            .get()
            .map(|dir| dir.join(format!("{name}.json")))
    })?
}

/// Saves the checkpoints of `key`; a log with no file changes leaves no file.
pub(crate) fn save_checkpoints(key: &str, log: &CheckpointLog) {
    let Some(path) = checkpoint_file(key) else {
        return;
    };
    if !log.has_changes() {
        let _ = std::fs::remove_file(path);
        return;
    }
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, log.to_json())?;
        std::fs::rename(&temporary, &path)
    };
    if let Err(error) = write() {
        tracing::warn!(%error, "the agent's checkpoints could not be saved");
    }
}

/// Forgets the checkpoints of `key`, in memory and on disk (the conversation was deleted).
pub(crate) fn forget_checkpoints(key: &str) {
    checkpoint_log(key).forget_from(0);
    if let Some(path) = checkpoint_file(key) {
        let _ = std::fs::remove_file(path);
    }
}

/// Tools an invoked agent limits the next turn of `key` to (task 0400).
fn tool_limits() -> &'static Mutex<HashMap<String, Vec<String>>> {
    static LIMITS: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();
    LIMITS.get_or_init(Mutex::default)
}

/// Limits the next turn of `key` to `tools` (what an invoked agent may call); an empty list
/// clears the limit.
pub(crate) fn limit_tools_for_next_turn(key: &str, tools: Vec<String>) {
    let mut limits = tool_limits().lock().unwrap_or_else(PoisonError::into_inner);
    if tools.is_empty() {
        limits.remove(key);
    } else {
        limits.insert(key.to_owned(), tools);
    }
}

/// The limit set for `key`, once: the turn that takes it is the one it was set for.
pub(crate) fn take_tool_limit(key: &str) -> Option<Vec<String>> {
    tool_limits()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(key)
}

/// The size of the conversation `key` as the provider counted it on the last call (task 0398).
pub(crate) fn prompt_tokens(key: &str) -> Arc<AtomicU64> {
    static COUNTS: OnceLock<Mutex<Keyed<AtomicU64>>> = OnceLock::new();
    shared(&COUNTS, key, AtomicU64::default)
}

/// Whether the provider's count says the conversation `key` is too long for `window` tokens.
pub(crate) fn outgrew_window(key: &str, window: Option<u32>) -> bool {
    window.is_some_and(|window| {
        fm_agent::needs_compaction_by_tokens(
            prompt_tokens(key).load(Ordering::Relaxed),
            u64::from(window),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoints_are_saved_and_resumed_after_a_restart() {
        let directory = tempfile::tempdir().unwrap();
        persist_checkpoints_in(directory.path().to_owned());
        // The directory is process-wide and the first call wins; use whichever is set.
        let Some(saved_in) = CHECKPOINT_DIRECTORY.get() else {
            return;
        };
        let log = checkpoint_log("saved-chat");
        log.begin_turn("edit a");
        log.record(&fm_agent::FileChange::between("a.txt", Some("old"), "new"));
        save_checkpoints("saved-chat", &log);
        let path = checkpoint_file("saved-chat").unwrap();
        assert!(path.starts_with(saved_in) && path.exists());
        // A restart: the in-memory log is gone, the file resumes it.
        let resumed = CheckpointLog::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(resumed.checkpoints(), log.checkpoints());
        assert_eq!(resumed.begin_turn("next"), 1, "turn numbers continue");
        // No change, no file; a key cannot name a path outside the directory.
        let quiet = CheckpointLog::new();
        quiet.begin_turn("just a question");
        save_checkpoints("quiet-chat", &quiet);
        assert!(!checkpoint_file("quiet-chat").unwrap().exists());
        assert_eq!(
            checkpoint_file("../../etc/passwd")
                .unwrap()
                .parent()
                .unwrap(),
            saved_in
        );
        forget_checkpoints("saved-chat");
        assert!(!path.exists());
    }

    #[test]
    fn an_agents_tool_limit_applies_to_one_turn_only() {
        assert_eq!(take_tool_limit("limit-a"), None);
        limit_tools_for_next_turn("limit-a", vec!["read_file".into()]);
        assert_eq!(
            take_tool_limit("limit-a"),
            Some(vec!["read_file".to_owned()])
        );
        assert_eq!(take_tool_limit("limit-a"), None, "taken once");
        limit_tools_for_next_turn("limit-b", vec!["grep".into()]);
        limit_tools_for_next_turn("limit-b", Vec::new());
        assert_eq!(take_tool_limit("limit-b"), None, "an empty list clears it");
    }

    #[test]
    fn a_reported_prompt_size_marks_a_conversation_as_outgrowing_its_window() {
        assert!(!outgrew_window("usage-a", Some(1000)));
        prompt_tokens("usage-a").store(900, Ordering::Relaxed);
        assert!(outgrew_window("usage-a", Some(1000)));
        assert!(!outgrew_window("usage-a", None));
        assert!(!outgrew_window("usage-b", Some(1000)));
    }

    #[test]
    fn a_conversation_gets_the_same_board_every_time() {
        let first = plan_board("conversation-a");
        first.set_todos(vec![fm_agent::TodoItem {
            content: "x".into(),
            status: fm_agent::TodoStatus::Pending,
        }]);
        assert_eq!(plan_board("conversation-a").todos().len(), 1);
        assert!(plan_board("conversation-b").todos().is_empty());
    }

    #[test]
    fn checkpoints_are_kept_per_conversation_too() {
        checkpoint_log("c-a").begin_turn("question");
        assert_eq!(checkpoint_log("c-a").checkpoints().len(), 1);
        assert!(checkpoint_log("c-b").checkpoints().is_empty());
    }
}
