//! Running the CPU work of an operation's items ahead of their turn (task 0536). The scheduler
//! still takes one item at a time, so conflicts, the journal, progress and pausing behave as
//! always; only the computing of the next items happens meanwhile, within a CPU budget shared by
//! the process and a memory budget per operation.
//!
//! Inputs are loaded and memory is reserved in item order, the item whose turn it is waiting and
//! the ones ahead only taking what is free, so a later item can never starve an earlier one.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::{Arc, LazyLock};

use fm_operations::ExecutionError;
use fm_vfs::VfsError;
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// Items computed at once, over all operations: a core is left for the rest of the application.
static CPU: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(cpu_budget())));

pub(crate) fn cpu_budget() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .saturating_sub(1)
        .clamp(1, 8)
}

/// One item's input and the memory, in MiB, that working on it takes.
pub(crate) struct Loaded<I> {
    pub(crate) input: I,
    pub(crate) mebibytes: u64,
}

/// A computed result; its memory stays reserved until this is dropped.
pub(crate) struct Computed<T> {
    pub(crate) value: T,
    _memory: OwnedSemaphorePermit,
}

struct State<I, T> {
    jobs: BTreeMap<usize, JoinHandle<Option<Computed<T>>>>,
    /// Loaded for a later item while there was no memory for it yet.
    staged: Option<(usize, Loaded<I>)>,
    /// The first item not yet asked for. Asking again for an earlier one computes it alone.
    next: usize,
}

type Work<I, T> = dyn Fn(I, &CancellationToken) -> T + Send + Sync;

pub(crate) struct TransformAhead<I, T> {
    memory: Arc<Semaphore>,
    budget: u32,
    cpu: Arc<Semaphore>,
    window: usize,
    /// Handed the operation's token, so that work which can stop does.
    work: Arc<Work<I, T>>,
    state: Mutex<State<I, T>>,
}

fn cancelled() -> ExecutionError {
    ExecutionError::Provider(VfsError::Cancelled)
}

impl<I: Send + 'static, T: Send + 'static> TransformAhead<I, T> {
    /// At most `window` items are loaded or computed at once, within `budget` MiB.
    pub(crate) fn new(
        window: usize,
        budget: u32,
        work: impl Fn(I, &CancellationToken) -> T + Send + Sync + 'static,
    ) -> Self {
        Self::with_cpu(Arc::clone(&CPU), window, budget, work)
    }

    fn with_cpu(
        cpu: Arc<Semaphore>,
        window: usize,
        budget: u32,
        work: impl Fn(I, &CancellationToken) -> T + Send + Sync + 'static,
    ) -> Self {
        let budget = budget.max(1);
        Self {
            memory: Arc::new(Semaphore::new(budget as usize)),
            budget,
            cpu,
            window: window.max(1),
            work: Arc::new(work),
            state: Mutex::new(State {
                jobs: BTreeMap::new(),
                staged: None,
                next: 0,
            }),
        }
    }

    /// An item bigger than the whole budget takes all of it and so runs alone.
    fn weight(&self, mebibytes: u64) -> u32 {
        u32::try_from(mebibytes)
            .unwrap_or(u32::MAX)
            .clamp(1, self.budget)
    }

    fn spawn(
        &self,
        input: I,
        memory: OwnedSemaphorePermit,
        cancellation: &CancellationToken,
    ) -> JoinHandle<Option<Computed<T>>> {
        let cpu = Arc::clone(&self.cpu);
        let work = Arc::clone(&self.work);
        let cancellation = cancellation.clone();
        tokio::spawn(async move {
            let slot = tokio::select! {
                // A slot freed at the same moment must not start cancelled work.
                biased;
                () = cancellation.cancelled() => return None,
                slot = cpu.acquire_owned() => slot.ok()?,
            };
            // The slot goes with the work, which is only interrupted where it looks itself.
            tokio::task::spawn_blocking(move || {
                let _slot = slot;
                Computed {
                    value: work(input, &cancellation),
                    _memory: memory,
                }
            })
            .await
            .ok()
        })
    }

    /// The result of item `index` of `count`, starting the ones after it meanwhile. `load`
    /// returns the input of an item, or `None` for one that needs no computing.
    pub(crate) async fn result<F, Fut>(
        &self,
        index: usize,
        count: usize,
        load: F,
        cancellation: &CancellationToken,
    ) -> Result<Option<Computed<T>>, ExecutionError>
    where
        F: Fn(usize) -> Fut,
        Fut: Future<Output = Result<Option<Loaded<I>>, ExecutionError>>,
    {
        let mut state = self.state.lock().await;
        let first_time = index >= state.next;
        state.next = state.next.max(index + 1);
        let job = match state.jobs.remove(&index) {
            Some(job) => job,
            None => {
                let loaded = match state.staged.take() {
                    Some((staged, loaded)) if staged == index => Some(loaded),
                    _ => load(index).await?,
                };
                let Some(loaded) = loaded else {
                    return Ok(None);
                };
                let weight = self.weight(loaded.mebibytes);
                let memory = tokio::select! {
                    () = cancellation.cancelled() => return Err(cancelled()),
                    memory = Arc::clone(&self.memory).acquire_many_owned(weight) =>
                        memory.map_err(|_| cancelled())?,
                };
                self.spawn(loaded.input, memory, cancellation)
            }
        };
        if first_time {
            for ahead in index + 1..count.min(index + self.window) {
                if state.jobs.contains_key(&ahead) {
                    continue;
                }
                let loaded = match state.staged.take() {
                    Some((staged, loaded)) if staged == ahead => loaded,
                    // A failure to load is reported when the item's turn comes.
                    _ => match load(ahead).await {
                        Ok(Some(loaded)) => loaded,
                        Ok(None) => continue,
                        Err(_) => break,
                    },
                };
                let weight = self.weight(loaded.mebibytes);
                let Ok(memory) = Arc::clone(&self.memory).try_acquire_many_owned(weight) else {
                    state.staged = Some((ahead, loaded));
                    break;
                };
                let job = self.spawn(loaded.input, memory, cancellation);
                state.jobs.insert(ahead, job);
            }
        }
        drop(state);
        let computed = tokio::select! {
            biased;
            () = cancellation.cancelled() => return Err(cancelled()),
            computed = job => computed.map_err(|error| ExecutionError::Failed(error.to_string()))?,
        };
        match computed {
            Some(computed) => Ok(Some(computed)),
            None if cancellation.is_cancelled() => Err(cancelled()),
            None => Err(ExecutionError::Failed("the computation stopped".into())),
        }
    }

    /// Drops everything computed or waiting.
    pub(crate) async fn clear(&self) {
        let mut state = self.state.lock().await;
        for job in std::mem::take(&mut state.jobs).into_values() {
            job.abort();
        }
        state.staged = None;
    }
}

#[cfg(test)]
mod tests;
