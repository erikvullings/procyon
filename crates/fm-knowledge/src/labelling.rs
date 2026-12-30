//! Labels indexed text with vocabularies in the background (task 0485).
//!
//! One job per vocabulary. A request that arrives while its job runs is queued, the newest one
//! per scope, so text indexed during a pass is labelled by the next one. The worker publishes a
//! pass only when it completes, so cancelling keeps the previous labels.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fm_semantic_worker::corpus_theme_storage::CorpusScope;
use fm_semantic_worker::corpus_themes::CorpusThemeError;
use fm_transport_dto::{LabellingJobDto, LabellingJobsDto};
use tokio_util::sync::CancellationToken;

use crate::corpus_themes::{CorpusThemeCapabilityError, CorpusThemeCoordinator};
use crate::semantic_vocabulary::Vocabulary;

#[derive(Default)]
struct Job {
    status: LabellingJobDto,
    cancellation: CancellationToken,
    /// Requests that arrived while running, by scope.
    queued: BTreeMap<String, Request>,
}

struct Request {
    coordinator: CorpusThemeCoordinator,
    scope: CorpusScope,
    vocabulary: Vocabulary,
}

/// The background labelling jobs of one host.
#[derive(Clone, Default)]
pub struct LabellingService {
    jobs: Arc<Mutex<BTreeMap<String, Job>>>,
}

impl LabellingService {
    fn jobs(&self) -> MutexGuard<'_, BTreeMap<String, Job>> {
        self.jobs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every vocabulary's latest job.
    #[must_use]
    pub fn status(&self) -> LabellingJobsDto {
        LabellingJobsDto {
            jobs: self.jobs().values().map(|job| job.status.clone()).collect(),
        }
    }

    /// Stops the job of a vocabulary and drops what was queued behind it.
    #[must_use]
    pub fn cancel(&self, vocabulary_id: &str) -> LabellingJobsDto {
        if let Some(job) = self.jobs().get_mut(vocabulary_id) {
            job.queued.clear();
            job.cancellation.cancel();
        }
        self.status()
    }

    /// Stops and forgets the job of a vocabulary that no longer exists.
    pub fn forget(&self, vocabulary_id: &str) {
        if let Some(job) = self.jobs().remove(vocabulary_id) {
            job.cancellation.cancel();
        }
    }

    /// Labels `scope` with `vocabulary`, now or after the running pass. Must be called within a
    /// Tokio runtime.
    pub fn start(
        &self,
        coordinator: CorpusThemeCoordinator,
        scope: CorpusScope,
        vocabulary: Vocabulary,
    ) {
        let id = vocabulary.id.as_str().to_owned();
        let mut jobs = self.jobs();
        let job = jobs.entry(id.clone()).or_default();
        let request = Request {
            coordinator,
            scope,
            vocabulary,
        };
        if job.status.running {
            // What waits behind the running pass labels with the newest concepts.
            for waiting in job.queued.values_mut() {
                waiting.vocabulary = request.vocabulary.clone();
            }
            job.queued.insert(request.scope.scope_key(), request);
            return;
        }
        job.cancellation = CancellationToken::new();
        job.status = LabellingJobDto {
            vocabulary_id: id.clone(),
            name: request.vocabulary.name.clone(),
            running: true,
            published: job.status.published,
            ..LabellingJobDto::default()
        };
        let cancellation = job.cancellation.clone();
        drop(jobs);
        let service = self.clone();
        tokio::spawn(async move { service.run(&id, request, cancellation).await });
    }

    async fn run(&self, id: &str, mut request: Request, mut cancellation: CancellationToken) {
        loop {
            let jobs = self.clone();
            let mut progress = |done, total| {
                if let Some(job) = jobs.jobs().get_mut(id) {
                    job.status.done = done;
                    job.status.total = total;
                }
            };
            let outcome = request
                .coordinator
                .label(
                    &request.scope,
                    &request.vocabulary,
                    &cancellation,
                    Some(&mut progress),
                )
                .await;
            let mut jobs = self.jobs();
            let Some(job) = jobs.get_mut(id) else {
                return;
            };
            // Forgotten, and possibly started again since: this task no longer owns the job.
            if cancellation.is_cancelled() && !job.cancellation.is_cancelled() {
                return;
            }
            match outcome {
                Ok(outcome) => {
                    job.status.error = None;
                    job.status.published += u64::from(!outcome.unchanged);
                }
                // Nothing indexed in this scope is not a failure.
                Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::EmptyScope)) => {}
                Err(_) if cancellation.is_cancelled() => {}
                Err(error) => job.status.error = Some(error.to_string()),
            }
            let stopped = cancellation.is_cancelled();
            let Some((_, next)) = job.queued.pop_first() else {
                job.status.running = false;
                job.status.cancelled = stopped;
                return;
            };
            // Cancelling empties the queue, so this request arrived after it and runs anew.
            if stopped {
                job.cancellation = CancellationToken::new();
                cancellation = job.cancellation.clone();
            }
            request = next;
        }
    }
}

#[cfg(test)]
#[path = "labelling_tests.rs"]
mod tests;
