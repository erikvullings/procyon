//! The kernel shared by the read-only viewer sessions (task 0416).
//!
//! DOCX, PowerPoint, structured-data and SQLite viewers all keep a map of open sessions, cap how
//! many may be open, look sessions up by id, close them (cancelling their in-flight work) and,
//! apart from SQLite, bind each session to the source revision it was opened on so a file that
//! changed underneath is reported as a conflict rather than served stale. This module owns those
//! rules once; a viewer supplies only its session type.
//!
//! # Cap
//!
//! A slot is reserved before an open does any work ([`ViewerSessions::reserve`]) and travels with
//! the session, so concurrent opens that are still reading cannot all pass a count taken before
//! any finishes. At the cap the open is rejected with `TOO_MANY_PREVIEWS`; nothing is evicted,
//! because closing a viewer the person is looking at would be worse than refusing a new one. A
//! slot is released when its session (or a failed open) is dropped.
//!
//! Dropping the last clone of a registry cancels every session it still holds.

use std::collections::HashMap;
use std::sync::Arc;

use fm_domain::EntrySummary;
use fm_vfs::{EntryRef, FileSystemProvider};
use tokio::sync::{OwnedSemaphorePermit, RwLock, Semaphore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::rejection::{Rejection, reason};

/// A fingerprint of a source file's identity: size, modification time and metadata revision.
pub(crate) fn source_revision(summary: &EntrySummary, size: u64) -> String {
    format!(
        "{size}:{}:{}",
        summary
            .modified_at
            .and_then(|value| value.timestamp_nanos_opt())
            .unwrap_or_default(),
        summary.metadata_revision
    )
}

/// A session's link to the file it was opened on.
pub(crate) struct SourceBinding {
    provider: Arc<dyn FileSystemProvider>,
    entry: EntryRef,
    revision: String,
    cancellation: CancellationToken,
}

impl SourceBinding {
    pub(crate) fn new(
        provider: Arc<dyn FileSystemProvider>,
        entry: EntryRef,
        revision: String,
        cancellation: CancellationToken,
    ) -> Self {
        Self {
            provider,
            entry,
            revision,
            cancellation,
        }
    }

    pub(crate) fn provider(&self) -> &Arc<dyn FileSystemProvider> {
        &self.provider
    }

    pub(crate) fn entry(&self) -> &EntryRef {
        &self.entry
    }

    pub(crate) fn revision(&self) -> &str {
        &self.revision
    }

    pub(crate) fn cancellation(&self) -> &CancellationToken {
        &self.cancellation
    }

    /// Fails with `FileRevisionConflict` (and cancels the session's work) when the source no
    /// longer has the revision the session was opened on.
    pub(crate) async fn validate(&self) -> Result<(), ApplicationError> {
        let summary = self
            .provider
            .inspect(&self.entry, self.cancellation.child_token())
            .await
            .map_err(ApplicationError::from)?;
        let size = self
            .provider
            .file_size(&self.entry, self.cancellation.child_token())
            .await
            .map_err(ApplicationError::from)?;
        let actual = source_revision(&summary, size);
        if actual != self.revision {
            self.cancellation.cancel();
            return Err(ApplicationError::FileRevisionConflict {
                expected_revision: self.revision.clone(),
                actual_revision: actual,
            });
        }
        Ok(())
    }
}

/// Cancels a token when dropped unless disarmed: an open that fails or is abandoned part-way
/// stops the reads it started.
pub(crate) struct CancelGuard {
    cancellation: CancellationToken,
    armed: bool,
}

impl CancelGuard {
    pub(crate) fn new(cancellation: CancellationToken) -> Self {
        Self {
            cancellation,
            armed: true,
        }
    }

    pub(crate) fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        if self.armed {
            self.cancellation.cancel();
        }
    }
}

/// One of a registry's limited places; held by the session it was reserved for.
pub(crate) struct SessionSlot {
    _permit: OwnedSemaphorePermit,
}

/// What a viewer session must offer the kernel.
pub(crate) trait ViewerSession: Send + Sync + 'static {
    /// Stops in-flight work for the session (closing, or the registry going away).
    fn cancel(&self);
}

struct Inner<S> {
    sessions: RwLock<HashMap<Uuid, Arc<S>>>,
    slots: Arc<Semaphore>,
    capacity: usize,
    /// Plural noun for the rejection text, for example "DOCX previews".
    noun: &'static str,
}

/// The open sessions of one viewer. Cheap to clone; clones share the same sessions.
pub(crate) struct ViewerSessions<S: ViewerSession> {
    inner: Arc<Guarded<S>>,
}

/// Owns the state and cancels the remaining sessions when the last registry clone goes away.
struct Guarded<S: ViewerSession>(Inner<S>);

impl<S: ViewerSession> Drop for Guarded<S> {
    fn drop(&mut self) {
        for session in self.0.sessions.get_mut().values() {
            session.cancel();
        }
    }
}

impl<S: ViewerSession> Clone for ViewerSessions<S> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<S: ViewerSession> ViewerSessions<S> {
    pub(crate) fn new(capacity: usize, noun: &'static str) -> Self {
        Self {
            inner: Arc::new(Guarded(Inner {
                sessions: RwLock::new(HashMap::new()),
                slots: Arc::new(Semaphore::new(capacity)),
                capacity,
                noun,
            })),
        }
    }

    /// Reserves a place for a session about to be opened, or rejects at the cap.
    pub(crate) fn reserve(&self) -> Result<SessionSlot, ApplicationError> {
        let inner = &self.inner.0;
        Arc::clone(&inner.slots)
            .try_acquire_owned()
            .map(|_permit| SessionSlot { _permit })
            .map_err(|_| {
                ApplicationError::from(
                    Rejection::new(
                        reason::TOO_MANY_PREVIEWS,
                        format!(
                            "at most {} {} may be open; close one first",
                            inner.capacity, inner.noun
                        ),
                    )
                    .with("max", inner.capacity),
                )
            })
    }

    #[cfg(test)]
    pub(crate) fn available_slots(&self) -> usize {
        self.inner.0.slots.available_permits()
    }

    pub(crate) async fn insert(&self, id: Uuid, session: Arc<S>) {
        self.inner.0.sessions.write().await.insert(id, session);
    }

    pub(crate) async fn get(&self, id: Uuid) -> Result<Arc<S>, ApplicationError> {
        self.inner
            .0
            .sessions
            .read()
            .await
            .get(&id)
            .cloned()
            .ok_or(ApplicationError::NotFound)
    }

    /// Removes a session and cancels its work; returns it for any viewer-specific teardown.
    pub(crate) async fn close(&self, id: Uuid) -> Result<Arc<S>, ApplicationError> {
        let session = self
            .inner
            .0
            .sessions
            .write()
            .await
            .remove(&id)
            .ok_or(ApplicationError::NotFound)?;
        session.cancel();
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    struct Probe {
        cancelled: AtomicBool,
        _slot: SessionSlot,
    }

    impl ViewerSession for Probe {
        fn cancel(&self) {
            self.cancelled.store(true, Ordering::SeqCst);
        }
    }

    fn sessions(capacity: usize) -> ViewerSessions<Probe> {
        ViewerSessions::new(capacity, "probes")
    }

    async fn open(
        sessions: &ViewerSessions<Probe>,
    ) -> Result<(Uuid, Arc<Probe>), ApplicationError> {
        let slot = sessions.reserve()?;
        let id = Uuid::new_v4();
        let probe = Arc::new(Probe {
            cancelled: AtomicBool::new(false),
            _slot: slot,
        });
        sessions.insert(id, Arc::clone(&probe)).await;
        Ok((id, probe))
    }

    #[tokio::test]
    async fn looks_sessions_up_and_reports_unknown_ids() {
        let sessions = sessions(2);
        let (id, probe) = open(&sessions).await.unwrap();
        assert!(Arc::ptr_eq(&sessions.get(id).await.unwrap(), &probe));
        assert!(matches!(
            sessions.get(Uuid::new_v4()).await,
            Err(ApplicationError::NotFound)
        ));
    }

    #[tokio::test]
    async fn rejects_opens_at_the_cap_and_frees_a_slot_on_close() {
        let sessions = sessions(2);
        let (first, probe) = open(&sessions).await.unwrap();
        let _second = open(&sessions).await.unwrap();
        let rejected = open(&sessions).await.err().expect("rejected at the cap");
        assert!(rejected.to_string().contains("at most 2 probes"));

        let closed = sessions.close(first).await.unwrap();
        assert!(Arc::ptr_eq(&closed, &probe));
        drop((closed, probe));
        assert!(open(&sessions).await.is_ok());
    }

    #[tokio::test]
    async fn a_reserved_but_unused_slot_counts_until_dropped() {
        let sessions = sessions(1);
        let slot = sessions.reserve().unwrap();
        assert!(sessions.reserve().is_err());
        drop(slot);
        assert!(sessions.reserve().is_ok());
    }

    #[tokio::test]
    async fn close_cancels_and_removes_the_session() {
        let sessions = sessions(2);
        let (id, probe) = open(&sessions).await.unwrap();
        sessions.close(id).await.unwrap();
        assert!(probe.cancelled.load(Ordering::SeqCst));
        assert!(matches!(
            sessions.close(id).await,
            Err(ApplicationError::NotFound)
        ));
    }

    #[tokio::test]
    async fn dropping_the_last_clone_cancels_remaining_sessions() {
        let sessions = sessions(2);
        let clone = sessions.clone();
        let (_, probe) = open(&sessions).await.unwrap();
        drop(sessions);
        assert!(!probe.cancelled.load(Ordering::SeqCst));
        drop(clone);
        assert!(probe.cancelled.load(Ordering::SeqCst));
    }

    #[test]
    fn cancel_guard_cancels_unless_disarmed() {
        let armed = CancellationToken::new();
        drop(CancelGuard::new(armed.clone()));
        assert!(armed.is_cancelled());

        let disarmed = CancellationToken::new();
        CancelGuard::new(disarmed.clone()).disarm();
        assert!(!disarmed.is_cancelled());
    }
}
