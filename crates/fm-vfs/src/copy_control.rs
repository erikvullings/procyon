//! Progress and pause for a provider's native copy (task 0492).
//!
//! A native copy runs on a blocking thread and cannot be driven by the async operation engine, so
//! the two sides meet in this shared cell: the copy adds the bytes it has written and waits while
//! `paused` is set, and the executor drains the byte count into the operation's progress and
//! mirrors its pause token here. Cancellation stays with the `CancellationToken`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

/// How often a paused copy looks again; short enough that resume and cancel feel immediate.
const PAUSE_POLL: Duration = Duration::from_millis(50);

/// Shared progress and pause state of one native copy.
#[derive(Debug, Default)]
pub struct CopyControl {
    written: AtomicU64,
    reported: AtomicU64,
    paused: AtomicBool,
}

impl CopyControl {
    /// Records `bytes` more written. Called by the copy after every chunk.
    pub fn add_written(&self, bytes: u64) {
        self.written.fetch_add(bytes, Ordering::Relaxed);
    }

    /// The bytes written since the last call, for the executor to report.
    pub fn take_new_bytes(&self) -> u64 {
        let written = self.written.load(Ordering::Relaxed);
        let reported = self.reported.swap(written, Ordering::Relaxed);
        written.saturating_sub(reported)
    }

    /// Sets whether the copy must wait. Called by the executor from its pause token.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    /// Blocks the calling (blocking) thread while paused; returns early once `cancellation`
    /// fires so a paused copy can still be cancelled.
    pub fn wait_while_paused(&self, cancellation: &CancellationToken) {
        while self.paused.load(Ordering::Acquire) && !cancellation.is_cancelled() {
            std::thread::sleep(PAUSE_POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_bytes_are_handed_out_once() {
        let control = CopyControl::default();
        control.add_written(10);
        control.add_written(5);
        assert_eq!(control.take_new_bytes(), 15);
        assert_eq!(control.take_new_bytes(), 0);
        control.add_written(1);
        assert_eq!(control.take_new_bytes(), 1);
    }

    #[test]
    fn a_paused_copy_wakes_on_cancel() {
        let control = CopyControl::default();
        control.set_paused(true);
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        control.wait_while_paused(&cancellation); // returns instead of hanging
    }
}
