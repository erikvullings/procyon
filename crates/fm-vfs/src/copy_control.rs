//! Progress and pause for a provider's native copy (task 0492).
//!
//! A native copy runs on a blocking thread and cannot be driven by the async operation engine, so
//! the two sides meet in this shared cell: the copy adds the bytes it has written and waits while
//! `paused` is set, and the executor drains the byte count into the operation's progress and
//! mirrors its pause token here. Cancellation stays with the `CancellationToken`.

use std::sync::OnceLock;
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
    digest_wanted: AtomicBool,
    drop_alternate_streams: AtomicBool,
    cloned: AtomicBool,
    digest: OnceLock<CopyDigest>,
}

/// The BLAKE3 digest and length of the bytes a native copy read from its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyDigest {
    /// BLAKE3 of the source's content as it was copied.
    pub blake3: [u8; 32],
    /// How many bytes that digest covers.
    pub bytes: u64,
}

impl CopyControl {
    /// Says the copy shares the source's blocks, so reading either reads the same data.
    pub fn note_clone(&self) {
        self.cloned.store(true, Ordering::Relaxed);
    }

    /// Whether the copy was made by [`Self::note_clone`].
    pub fn is_clone(&self) -> bool {
        self.cloned.load(Ordering::Relaxed)
    }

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

    /// Asks a copy whose system call carries every alternate data stream (Windows) to leave all
    /// but the mark-of-the-web behind, because the operation does not keep them.
    pub fn drop_alternate_streams(&self) {
        self.drop_alternate_streams.store(true, Ordering::Release);
    }

    /// Whether [`drop_alternate_streams`](Self::drop_alternate_streams) was called.
    #[must_use]
    pub fn drops_alternate_streams(&self) -> bool {
        self.drop_alternate_streams.load(Ordering::Acquire)
    }

    /// Asks the copy to hash the source while it copies, so that verifying it need not read the
    /// source again (task 0495). A copy that moves no data through this process (a clone, a
    /// server-side copy) leaves no digest.
    pub fn request_digest(&self) {
        self.digest_wanted.store(true, Ordering::Release);
    }

    /// Whether [`request_digest`](Self::request_digest) was called.
    #[must_use]
    pub fn wants_digest(&self) -> bool {
        self.digest_wanted.load(Ordering::Acquire)
    }

    /// Records the digest of a finished copy.
    pub fn set_digest(&self, digest: CopyDigest) {
        // One control serves one copy, so there is never a second value to keep.
        let _ = self.digest.set(digest);
    }

    /// The digest of the finished copy, if it was asked for and the copy read the source.
    #[must_use]
    pub fn digest(&self) -> Option<CopyDigest> {
        self.digest.get().copied()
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
