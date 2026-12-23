//! Reporting how far a pass through a remote archive has come (task 0499).

use fm_domain::Location;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// One step of a pass through a remote archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScanUpdate {
    /// Bytes of the archive read so far.
    pub bytes_read: u64,
    /// Size of the archive file.
    pub total_bytes: u64,
    /// Whether the pass is over, completed or not.
    pub done: bool,
}

type ScanCallback = Arc<dyn Fn(&Location, ScanUpdate) + Send + Sync>;

/// Who hears about passes, if anyone.
#[derive(Clone, Default)]
pub(crate) struct ScanObserver(Option<ScanCallback>);

impl std::fmt::Debug for ScanObserver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ScanObserver")
    }
}

impl ScanObserver {
    pub(crate) fn new(callback: impl Fn(&Location, ScanUpdate) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(callback)))
    }

    /// The report of one pass concerning `location`, when somebody listens.
    pub(crate) fn report(&self, location: &Location) -> Option<ScanReport> {
        self.0.clone().map(|observer| ScanReport {
            observer,
            location: location.clone(),
            total: AtomicU64::new(0),
        })
    }
}

/// One pass over a remote archive. Dropping it says the pass is over, however it ended.
pub(crate) struct ScanReport {
    observer: ScanCallback,
    location: Location,
    /// The file's size once anything was reported, else zero.
    total: AtomicU64,
}

impl ScanReport {
    pub(crate) fn progress(&self, bytes_read: u64, total_bytes: u64) {
        self.total.store(total_bytes, Ordering::Relaxed);
        self.send(bytes_read, total_bytes, false);
    }

    fn send(&self, bytes_read: u64, total_bytes: u64, done: bool) {
        (self.observer)(
            &self.location,
            ScanUpdate {
                bytes_read,
                total_bytes,
                done,
            },
        );
    }
}

impl Drop for ScanReport {
    fn drop(&mut self) {
        let total = self.total.load(Ordering::Relaxed);
        if total > 0 {
            self.send(total, total, true);
        }
    }
}
