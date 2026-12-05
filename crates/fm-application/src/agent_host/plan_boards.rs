//! The todo list and approved plan of every conversation and terminal session (task 0396), kept
//! in memory between requests and handed to each request through the session.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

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

impl<T: Default> Keyed<T> {
    fn get(&mut self, key: &str) -> Arc<T> {
        self.order.retain(|known| known != key);
        self.order.push(key.to_owned());
        if let Some(found) = self.by_key.get(key) {
            return Arc::clone(found);
        }
        let made = Arc::new(T::default());
        self.by_key.insert(key.to_owned(), Arc::clone(&made));
        while self.order.len() > MAX_ENTRIES {
            let oldest = self.order.remove(0);
            self.by_key.remove(&oldest);
        }
        made
    }
}

fn shared<T: Default + Send + Sync + 'static>(
    cell: &'static OnceLock<Mutex<Keyed<T>>>,
    key: &str,
) -> Arc<T> {
    cell.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key)
}

/// The board of the conversation or session `key`, made on first use.
pub(crate) fn plan_board(key: &str) -> Arc<PlanBoard> {
    static BOARDS: OnceLock<Mutex<Keyed<PlanBoard>>> = OnceLock::new();
    shared(&BOARDS, key)
}

/// The checkpoints of the conversation or session `key` (task 0397), made on first use.
pub(crate) fn checkpoint_log(key: &str) -> Arc<CheckpointLog> {
    static LOGS: OnceLock<Mutex<Keyed<CheckpointLog>>> = OnceLock::new();
    shared(&LOGS, key)
}

/// The size of the conversation `key` as the provider counted it on the last call (task 0398).
pub(crate) fn prompt_tokens(key: &str) -> Arc<AtomicU64> {
    static COUNTS: OnceLock<Mutex<Keyed<AtomicU64>>> = OnceLock::new();
    shared(&COUNTS, key)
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
