//! One registry for background scan jobs (task 0415).
//!
//! Link doctor, music duplicates and snapshots are all "start a job, poll pages of its results,
//! cancel it" capabilities. This module owns the parts they share: id allocation, spawning,
//! cancellation, cancel-on-drop, bounded retention of finished jobs and offset/limit paging with
//! a progress snapshot. A capability supplies only its immutable parameters `P` (the roots, the
//! job kind), its mutable state `S` and the future that fills the state in.
//!
//! # Retention
//!
//! Running jobs are never evicted. Once more than [`MAX_FINISHED_JOBS`] finished jobs are held,
//! the oldest finished ones (by start order) are dropped whenever a new job starts, so their
//! results stop being pageable and later lookups answer `NotFound`. Eviction is count-based on
//! purpose: it needs no clock, is deterministic and bounds memory by `MAX_FINISHED_JOBS` result
//! sets per capability. Dropping the registry cancels every job still running.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::rejection::{Rejection, reason};

/// Largest page any paged endpoint returns.
pub(crate) const MAX_PAGE_LIMIT: u16 = 500;

/// Finished jobs kept (and pageable) per registry.
pub(crate) const MAX_FINISHED_JOBS: usize = 16;

/// Clamps a caller-supplied page size to `1..=MAX_PAGE_LIMIT`.
pub(crate) fn clamp_page_limit(limit: u16) -> u16 {
    limit.clamp(1, MAX_PAGE_LIMIT)
}

/// Rejects a scan request that names no roots.
pub(crate) fn require_roots<T>(roots: &[T]) -> Result<(), ApplicationError> {
    if roots.is_empty() {
        return Err(ApplicationError::from(Rejection::new(
            reason::ROOT_REQUIRED,
            "at least one root must be supplied",
        )));
    }
    Ok(())
}

/// The mutable, pageable state of a job.
pub(crate) trait JobState: Send + 'static {
    type Item: Clone;

    /// The results accumulated so far, in stable order.
    fn items(&self) -> &[Self::Item];

    /// Whether the job has stopped (completed or cancelled); only such jobs may be evicted.
    fn is_finished(&self) -> bool;
}

/// A job's shared handle: immutable parameters, cancellation and guarded state.
pub(crate) struct Job<P, S> {
    params: P,
    cancellation: CancellationToken,
    state: Mutex<S>,
}

impl<P, S> Job<P, S> {
    pub(crate) fn params(&self) -> &P {
        &self.params
    }

    pub(crate) fn cancellation(&self) -> &CancellationToken {
        &self.cancellation
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut S)) {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

/// The requested window onto a job's items.
pub(crate) struct PageWindow<T> {
    pub(crate) offset: u64,
    pub(crate) limit: u16,
    pub(crate) total: u64,
    pub(crate) has_more: bool,
    pub(crate) items: Vec<T>,
}

struct Jobs<P, S> {
    by_id: HashMap<Uuid, Arc<Job<P, S>>>,
    /// Start order, oldest first.
    order: VecDeque<Uuid>,
}

pub(crate) struct JobRegistry<P, S> {
    jobs: Mutex<Jobs<P, S>>,
    max_finished: usize,
}

impl<P, S> Default for JobRegistry<P, S> {
    fn default() -> Self {
        Self::with_retention(MAX_FINISHED_JOBS)
    }
}

impl<P, S> JobRegistry<P, S> {
    pub(crate) fn with_retention(max_finished: usize) -> Self {
        Self {
            jobs: Mutex::new(Jobs {
                by_id: HashMap::new(),
                order: VecDeque::new(),
            }),
            max_finished,
        }
    }
}

impl<P, S> JobRegistry<P, S>
where
    P: Send + Sync + 'static,
    S: JobState,
{
    /// Registers a job and spawns `run(job)` on the current Tokio runtime.
    pub(crate) fn start<F, Fut>(&self, params: P, state: S, run: F) -> Uuid
    where
        F: FnOnce(Arc<Job<P, S>>) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let id = Uuid::new_v4();
        let job = Arc::new(Job {
            params,
            cancellation: CancellationToken::new(),
            state: Mutex::new(state),
        });
        {
            let mut jobs = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
            self.evict_finished(&mut jobs);
            jobs.by_id.insert(id, Arc::clone(&job));
            jobs.order.push_back(id);
        }
        tokio::spawn(run(job));
        id
    }

    fn evict_finished(&self, jobs: &mut Jobs<P, S>) {
        let finished = |job: &Arc<Job<P, S>>| {
            job.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_finished()
        };
        let mut surplus = jobs
            .by_id
            .values()
            .filter(|job| finished(job))
            .count()
            .saturating_sub(self.max_finished);
        if surplus == 0 {
            return;
        }
        let Jobs { by_id, order } = jobs;
        order.retain(|id| {
            if surplus > 0 && by_id.get(id).is_some_and(finished) {
                by_id.remove(id);
                surplus -= 1;
                return false;
            }
            true
        });
    }

    fn job(&self, id: Uuid) -> Result<Arc<Job<P, S>>, ApplicationError> {
        self.jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .by_id
            .get(&id)
            .cloned()
            .ok_or(ApplicationError::NotFound)
    }

    /// Requests prompt cancellation of a job.
    pub(crate) fn cancel(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.job(id)?.cancellation.cancel();
        Ok(())
    }

    /// Builds a response from a window of the job's items plus its parameters and state.
    pub(crate) fn page<R>(
        &self,
        id: Uuid,
        offset: u64,
        limit: u16,
        build: impl FnOnce(&P, &S, PageWindow<S::Item>) -> R,
    ) -> Result<R, ApplicationError> {
        let job = self.job(id)?;
        let limit = clamp_page_limit(limit);
        let state = job.state.lock().unwrap_or_else(PoisonError::into_inner);
        let items = state.items();
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(items.len());
        let end = (start + usize::from(limit)).min(items.len());
        let window = PageWindow {
            offset,
            limit,
            total: items.len() as u64,
            has_more: end < items.len(),
            items: items[start..end].to_vec(),
        };
        Ok(build(&job.params, &state, window))
    }
}

impl<P, S> Drop for JobRegistry<P, S> {
    fn drop(&mut self) {
        let jobs = self.jobs.get_mut().unwrap_or_else(PoisonError::into_inner);
        for job in jobs.by_id.values() {
            job.cancellation.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    struct Numbers {
        items: Vec<u32>,
        done: bool,
    }

    impl JobState for Numbers {
        type Item = u32;
        fn items(&self) -> &[u32] {
            &self.items
        }
        fn is_finished(&self) -> bool {
            self.done
        }
    }

    type Registry = JobRegistry<&'static str, Numbers>;

    fn numbers(items: Vec<u32>, done: bool) -> Numbers {
        Numbers { items, done }
    }

    /// A job that finishes immediately.
    fn start_finished(registry: &Registry, items: Vec<u32>) -> Uuid {
        registry.start("p", numbers(items, false), |job| async move {
            job.update(|state| state.done = true);
        })
    }

    /// A job that runs until cancelled, then finishes.
    fn start_until_cancelled(registry: &Registry) -> Uuid {
        registry.start("p", numbers(Vec::new(), false), |job| async move {
            job.cancellation().cancelled().await;
            job.update(|state| state.done = true);
        })
    }

    async fn wait_until_finished(registry: &Registry, id: Uuid) {
        for _ in 0..200 {
            if registry.page(id, 0, 1, |_, state, _| state.done).unwrap() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("job did not finish");
    }

    fn page_of(registry: &Registry, id: Uuid, offset: u64, limit: u16) -> PageWindow<u32> {
        registry
            .page(id, offset, limit, |_, _, window| window)
            .unwrap()
    }

    #[tokio::test]
    async fn pages_a_jobs_items_with_offset_limit_and_has_more() {
        let registry = Registry::default();
        let id = start_finished(&registry, (0..10).collect());
        wait_until_finished(&registry, id).await;

        let first = page_of(&registry, id, 0, 4);
        assert_eq!(first.items, vec![0, 1, 2, 3]);
        assert_eq!((first.total, first.has_more), (10, true));

        let last = page_of(&registry, id, 8, 4);
        assert_eq!(last.items, vec![8, 9]);
        assert!(!last.has_more);

        let beyond = page_of(&registry, id, 99, 4);
        assert!(beyond.items.is_empty());
        assert!(!beyond.has_more);
    }

    #[tokio::test]
    async fn clamps_the_page_limit() {
        let registry = Registry::default();
        let id = start_finished(&registry, (0..600).collect());
        wait_until_finished(&registry, id).await;

        assert_eq!(page_of(&registry, id, 0, 0).limit, 1);
        let window = page_of(&registry, id, 0, u16::MAX);
        assert_eq!(window.limit, MAX_PAGE_LIMIT);
        assert_eq!(window.items.len(), usize::from(MAX_PAGE_LIMIT));
    }

    #[tokio::test]
    async fn unknown_jobs_are_not_found() {
        let registry = Registry::default();
        let unknown = Uuid::new_v4();
        assert!(matches!(
            registry.cancel(unknown),
            Err(ApplicationError::NotFound)
        ));
        assert!(matches!(
            registry.page(unknown, 0, 1, |_, _, _| ()),
            Err(ApplicationError::NotFound)
        ));
    }

    #[tokio::test]
    async fn cancel_reaches_the_running_job() {
        let registry = Registry::default();
        let id = start_until_cancelled(&registry);
        assert!(!registry.page(id, 0, 1, |_, s, _| s.done).unwrap());
        registry.cancel(id).unwrap();
        wait_until_finished(&registry, id).await;
    }

    #[tokio::test]
    async fn params_are_visible_to_the_page_builder() {
        let registry = Registry::default();
        let id = start_finished(&registry, vec![]);
        assert_eq!(registry.page(id, 0, 1, |p, _, _| *p).unwrap(), "p");
    }

    #[tokio::test]
    async fn evicts_the_oldest_finished_jobs_beyond_the_retention() {
        let registry = Registry::with_retention(2);
        let mut ids = Vec::new();
        for n in 0..3 {
            let id = start_finished(&registry, vec![n]);
            wait_until_finished(&registry, id).await;
            ids.push(id);
        }
        // Starting a fourth job trims the finished set to the two most recent.
        let fourth = start_finished(&registry, vec![9]);
        assert!(matches!(
            registry.cancel(ids[0]),
            Err(ApplicationError::NotFound)
        ));
        assert!(registry.cancel(ids[1]).is_ok());
        assert!(registry.cancel(ids[2]).is_ok());
        assert!(registry.cancel(fourth).is_ok());
    }

    #[tokio::test]
    async fn running_jobs_are_never_evicted() {
        let registry = Registry::with_retention(0);
        let running = start_until_cancelled(&registry);
        for n in 0..3 {
            let id = start_finished(&registry, vec![n]);
            wait_until_finished(&registry, id).await;
        }
        let _ = start_finished(&registry, vec![]);
        assert!(registry.cancel(running).is_ok());
    }

    #[tokio::test]
    async fn dropping_the_registry_cancels_running_jobs() {
        let registry = Registry::default();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        registry.start("p", numbers(Vec::new(), false), |job| async move {
            job.cancellation().cancelled().await;
            let _ = sender.send(());
        });
        drop(registry);
        tokio::time::timeout(Duration::from_secs(2), receiver)
            .await
            .expect("cancelled in time")
            .expect("signal sent");
    }

    #[test]
    fn require_roots_rejects_an_empty_list() {
        assert!(require_roots::<u8>(&[]).is_err());
        assert!(require_roots(&[1]).is_ok());
    }
}
