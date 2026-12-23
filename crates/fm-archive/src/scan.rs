//! Passes through a remote archive: what they report and how they are cancelled (task 0499).

use fm_domain::Location;
use fm_vfs::VfsError;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// How far a pass moves between two progress reports.
const PROGRESS_STEP: u64 = 1024 * 1024;

/// One step of a pass through a remote archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScanUpdate {
    /// Which pass this is; [`crate::ArchiveFileSystemProvider::cancel_scan`] stops it.
    pub scan_id: Uuid,
    /// Bytes of the archive read so far.
    pub bytes_read: u64,
    /// Size of the archive file.
    pub total_bytes: u64,
    /// Whether the pass is over, completed or not.
    pub done: bool,
}

type ScanCallback = Arc<dyn Fn(&Location, ScanUpdate) + Send + Sync>;
type Running = Arc<Mutex<HashMap<Uuid, CancellationToken>>>;

/// Who hears about passes, and which of them are running.
#[derive(Clone, Default)]
pub(crate) struct Scans {
    observer: Option<ScanCallback>,
    running: Running,
}

impl std::fmt::Debug for Scans {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Scans")
    }
}

impl Scans {
    pub(crate) fn observe(
        &mut self,
        callback: impl Fn(&Location, ScanUpdate) + Send + Sync + 'static,
    ) {
        self.observer = Some(Arc::new(callback));
    }

    pub(crate) fn cancel(&self, scan_id: Uuid) -> bool {
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        running
            .get(&scan_id)
            .map(CancellationToken::cancel)
            .is_some()
    }

    /// A pass concerning `location`, and the token its reads must obey.
    pub(crate) fn begin(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> (Arc<Pass>, CancellationToken) {
        let token = cancellation.child_token();
        let scan_id = Uuid::new_v4();
        if self.observer.is_some() {
            self.running
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(scan_id, token.clone());
        }
        let pass = Pass {
            scan_id,
            cancellation: token.clone(),
            observer: self.observer.clone(),
            running: Arc::clone(&self.running),
            location: location.clone(),
            scanning: AtomicBool::new(false),
            reported: AtomicU64::new(0),
            total: AtomicU64::new(0),
        };
        (Arc::new(pass), token)
    }
}

/// One pass over a remote archive. Only a full pass ([`Pass::start`]) reports anything.
/// Dropping it says the pass is over, however it ended.
pub(crate) struct Pass {
    scan_id: Uuid,
    cancellation: CancellationToken,
    observer: Option<ScanCallback>,
    running: Running,
    location: Location,
    scanning: AtomicBool,
    /// Bytes at the last report.
    reported: AtomicU64,
    /// The file's size once anything was reported, else zero.
    total: AtomicU64,
}

impl Pass {
    /// What a failed read of this pass means: once cancelled, any failure is that.
    pub(crate) fn outcome<T>(&self, result: Result<T, VfsError>) -> Result<T, VfsError> {
        result.map_err(|error| match self.cancellation.is_cancelled() {
            true => VfsError::Cancelled,
            false => error,
        })
    }

    /// From here on the whole archive is being read through.
    pub(crate) fn start(&self) {
        self.scanning.store(true, Ordering::Relaxed);
    }

    /// Reports `position` of `total`, at most once per step.
    pub(crate) fn advance(&self, position: u64, total: u64) {
        if !self.scanning.load(Ordering::Relaxed) {
            return;
        }
        let first = self.total.load(Ordering::Relaxed) == 0;
        let reported = self.reported.load(Ordering::Relaxed);
        if first
            || position >= reported.saturating_add(PROGRESS_STEP)
            || (position >= total && reported < total)
        {
            self.total.store(total, Ordering::Relaxed);
            self.reported.store(position, Ordering::Relaxed);
            self.send(position.min(total), total, false);
        }
    }

    fn send(&self, bytes_read: u64, total_bytes: u64, done: bool) {
        if let Some(observer) = &self.observer {
            observer(
                &self.location,
                ScanUpdate {
                    scan_id: self.scan_id,
                    bytes_read,
                    total_bytes,
                    done,
                },
            );
        }
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.scan_id);
        let total = self.total.load(Ordering::Relaxed);
        if total > 0 {
            self.send(total, total, true);
        }
    }
}
