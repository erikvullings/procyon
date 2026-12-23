//! Stopping what a turn is doing: Ctrl-C and the time limit. A chat goes on after a stopped turn,
//! so the token is renewed before the next one.

use std::sync::{Arc, Mutex, PoisonError};

use tokio_util::sync::CancellationToken;

/// The stop signal of a run, shared by everything that works for it.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<Mutex<CancellationToken>>);

impl Stop {
    /// The token of the current turn.
    pub fn token(&self) -> CancellationToken {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Stops the current turn.
    pub fn stop(&self) {
        self.token().cancel();
    }

    /// Whether the current turn was stopped.
    pub fn is_stopped(&self) -> bool {
        self.token().is_cancelled()
    }

    /// Readies the signal for another turn.
    pub fn renew(&self) {
        let mut token = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if token.is_cancelled() {
            *token = CancellationToken::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renewed_signal_is_not_stopped_and_clones_share_it() {
        let stop = Stop::default();
        let other = stop.clone();
        let first = stop.token();
        other.stop();
        assert!(stop.is_stopped());
        stop.renew();
        assert!(!other.is_stopped());
        assert!(first.is_cancelled());
    }
}
