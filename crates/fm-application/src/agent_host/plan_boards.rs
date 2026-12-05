//! The todo list and approved plan of every conversation and terminal session (task 0396), kept
//! in memory between requests and handed to each request through the session.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use fm_agent::PlanBoard;

/// Most boards kept; the oldest requested go first, since a conversation that no one asks in any
/// more needs none.
const MAX_BOARDS: usize = 256;

#[derive(Default)]
struct Boards {
    by_key: HashMap<String, Arc<PlanBoard>>,
    order: Vec<String>,
}

/// The board of the conversation or session `key`, made on first use.
pub(crate) fn plan_board(key: &str) -> Arc<PlanBoard> {
    static BOARDS: OnceLock<Mutex<Boards>> = OnceLock::new();
    let mut boards = BOARDS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    boards.order.retain(|known| known != key);
    boards.order.push(key.to_owned());
    if let Some(board) = boards.by_key.get(key) {
        return Arc::clone(board);
    }
    let board = Arc::new(PlanBoard::new());
    boards.by_key.insert(key.to_owned(), Arc::clone(&board));
    while boards.order.len() > MAX_BOARDS {
        let oldest = boards.order.remove(0);
        boards.by_key.remove(&oldest);
    }
    board
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
