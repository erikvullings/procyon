//! Stopping what a turn is doing: Ctrl-C, the time limit, and the system asking the program to
//! leave. A chat goes on after a stopped turn, so the token is renewed before the next one, unless
//! the whole run is over.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// Why a run is over, whatever is still wanted of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The time limit has passed.
    TimeLimit(Duration),
    /// The system or a closed terminal asked the program to end.
    Signal,
    /// Nobody reads the answer any more.
    OutputClosed,
}

#[derive(Debug, Default)]
struct State {
    token: CancellationToken,
    ending: Option<Ending>,
}

/// The stop signal of a run, shared by everything that works for it.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<Mutex<State>>);

impl Stop {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The token of the current turn.
    pub fn token(&self) -> CancellationToken {
        self.state().token.clone()
    }

    /// Stops the current turn.
    pub fn stop(&self) {
        self.token().cancel();
    }

    /// Stops the current turn and lets no other begin.
    pub fn end(&self, ending: Ending) {
        let mut state = self.state();
        state.ending.get_or_insert(ending);
        state.token.cancel();
    }

    /// Whether the current turn was stopped.
    pub fn is_stopped(&self) -> bool {
        self.token().is_cancelled()
    }

    /// Whether the run is over, not only the turn.
    pub fn is_ended(&self) -> bool {
        self.state().ending.is_some()
    }

    /// Why a stopped run has no answer, for the person.
    pub fn reason(&self) -> String {
        match self.state().ending {
            Some(Ending::TimeLimit(limit)) => {
                format!("stopped after the {}-second limit", limit.as_secs())
            }
            Some(Ending::OutputClosed) => "stopped: nothing reads the answer any more".to_owned(),
            Some(Ending::Signal) | None => "the run was stopped".to_owned(),
        }
    }

    /// Readies the signal for another turn, when the run is not over.
    pub fn renew(&self) {
        let mut state = self.state();
        if state.ending.is_none() && state.token.is_cancelled() {
            state.token = CancellationToken::new();
        }
    }

    /// What `work` gives, or `None` when it is stopped first.
    pub async fn unless<W: Future>(&self, work: W) -> Option<W::Output> {
        let token = self.token();
        tokio::select! {
            biased;
            () = token.cancelled() => None,
            done = work => Some(done),
        }
    }
}

/// Stops a run when it should be, until dropped.
#[derive(Debug)]
pub struct Watch(Vec<JoinHandle<()>>);

impl Drop for Watch {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

/// Stops `stop`'s turn at Ctrl-C, and its run after `limit` or when the system says so.
pub fn watch(stop: &Stop, limit: Option<Duration>) -> Watch {
    let mut tasks = vec![tokio::spawn({
        let stop = stop.clone();
        async move {
            while tokio::signal::ctrl_c().await.is_ok() {
                if !stop.is_stopped() {
                    eprintln!("· stopping the turn…");
                }
                stop.stop();
            }
        }
    })];
    if let Some(limit) = limit {
        let stop = stop.clone();
        tasks.push(tokio::spawn(async move {
            tokio::time::sleep(limit).await;
            stop.end(Ending::TimeLimit(limit));
        }));
    }
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        // Commands have process groups of their own: ending them is ours to do.
        for kind in [SignalKind::terminate(), SignalKind::hangup()] {
            if let Ok(mut asked) = signal(kind) {
                let stop = stop.clone();
                tasks.push(tokio::spawn(async move {
                    if asked.recv().await.is_some() {
                        stop.end(Ending::Signal);
                    }
                }));
            }
        }
    }
    Watch(tasks)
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

    #[test]
    fn a_run_that_is_over_starts_no_other_turn() {
        let stop = Stop::default();
        stop.end(Ending::TimeLimit(Duration::from_secs(3)));
        stop.end(Ending::Signal);
        stop.renew();
        assert!(stop.is_stopped() && stop.is_ended());
        assert_eq!(stop.reason(), "stopped after the 3-second limit");
    }

    #[tokio::test]
    async fn the_time_limit_ends_what_is_waited_for() {
        let stop = Stop::default();
        let _watch = watch(&stop, Some(Duration::from_millis(20)));
        let waited = stop.unless(std::future::pending::<()>()).await;
        assert_eq!(waited, None);
        assert!(stop.is_ended());
    }
}
