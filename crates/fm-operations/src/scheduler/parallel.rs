//! Running several independent plan items at once (task 0563).
//!
//! Only the easy path is run here: an item that completes or is skipped. Anything else (a
//! conflict, an error, a retryable failure) is handed back to run alone, where the sequential
//! loop deals with it as it always has, with nothing else in flight.

use futures::stream::{FuturesUnordered, StreamExt};

use super::{ItemProgressReporter, Job, JobJournal, Scheduler};
use crate::{ExecutionError, ExecutionOutcome, OperationExecutor, PlanItem};
use std::collections::VecDeque;
use std::sync::{Mutex, atomic::AtomicU64};

/// How many items run at once. More gains little on one local disk.
const PARALLEL_ITEMS: usize = 4;

impl Scheduler {
    /// Runs `first` and the eligible items that follow it in `pending`, and returns those that
    /// must be run again alone, in order. Returns only when nothing is in flight.
    pub(super) async fn run_parallel(
        &self,
        job: &Job,
        executor: &dyn OperationExecutor,
        journal: Option<&JobJournal>,
        publisher: &Mutex<super::ProgressPublisher>,
        first: PlanItem,
        pending: &mut VecDeque<PlanItem>,
    ) -> Vec<PlanItem> {
        let snapshot = job.snapshot();
        let resolution = job.lock().apply_to_all;
        let mut started = 0_usize;
        let mut run = |item: PlanItem| {
            let snapshot = &snapshot;
            let order = started;
            started += 1;
            async move {
                let reporter = ItemProgressReporter {
                    scheduler: self,
                    job,
                    publisher,
                    current_entry: item.entry.clone(),
                    reported_bytes: AtomicU64::new(0),
                    journal,
                };
                let result: Result<ExecutionOutcome, ExecutionError> = executor
                    .execute(
                        snapshot,
                        &item,
                        resolution,
                        &reporter,
                        &job.pause,
                        &job.cancellation,
                    )
                    .await;
                match &result {
                    Ok(
                        ExecutionOutcome::Completed | ExecutionOutcome::CompletedWithWarnings(_),
                    ) => {
                        reporter.finish_completed(item.bytes);
                        if let Some(journal) = journal {
                            journal.committed(&item);
                        }
                    }
                    Ok(_) => {}
                    Err(_) => reporter.rollback(),
                }
                (order, item, result)
            }
        };
        let mut alone = Vec::new();
        let mut in_flight = FuturesUnordered::new();
        in_flight.push(run(first));
        loop {
            while in_flight.len() < PARALLEL_ITEMS
                && alone.is_empty()
                && !job.pause.is_paused()
                && !job.is_cancelled()
                && pending
                    .front()
                    .is_some_and(|next| executor.parallel_item(&snapshot, next))
            {
                in_flight.extend(pending.pop_front().map(&mut run));
            }
            let Some((order, item, result)) = in_flight.next().await else {
                alone.sort_by_key(|(order, _)| *order);
                return alone.into_iter().map(|(_, item)| item).collect();
            };
            let mut state = job.lock();
            match result {
                Ok(ExecutionOutcome::Completed | ExecutionOutcome::Skipped) => {}
                Ok(
                    ExecutionOutcome::CompletedWithWarnings(errors)
                    | ExecutionOutcome::BulkCompleted(errors),
                ) => state.operation.errors.extend(errors),
                Err(_) => {
                    alone.push((order, item));
                    continue;
                }
            }
            state.operation.progress.completed_items =
                state.operation.progress.completed_items.saturating_add(1);
            state.operation.progress.current_entry = Some(item.entry);
        }
    }
}
