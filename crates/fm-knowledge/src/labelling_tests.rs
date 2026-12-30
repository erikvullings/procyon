use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use fm_semantic_worker::corpus_themes::{
    CorpusThemeConfig, CorpusThemeStatus, CorpusThemes, ThemeSources,
};
use fm_semantic_worker::vocabulary_labelling::{
    ConceptLexicalLabel, LabellingConfig, LabellingOutcome,
};
use tokio::sync::Semaphore;

use super::*;
use crate::corpus_themes::{ConceptTexts, CorpusThemeCapability};
use crate::semantic_vocabulary::import_skos_json;

/// Labels one scope per released permit.
struct Gate {
    permits: Semaphore,
    passes: AtomicU64,
}

#[async_trait]
impl CorpusThemeCapability for Gate {
    async fn status(
        &self,
        _scope: CorpusScope,
    ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    async fn analyze(
        &self,
        _scope: CorpusScope,
        _config: CorpusThemeConfig,
        _cancellation: &CancellationToken,
    ) -> Result<CorpusThemes, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    async fn theme_sources(
        &self,
        _scope: CorpusScope,
        _theme: Option<u32>,
        _fingerprint: String,
        _limit: usize,
        _cancellation: &CancellationToken,
    ) -> Result<ThemeSources, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    async fn label_vocabulary_with_progress_and_options(
        &self,
        _scope: CorpusScope,
        _vocabulary_id: String,
        _request_digest: String,
        _concepts: Vec<ConceptTexts>,
        _lexical_labels: Vec<ConceptLexicalLabel>,
        _config: LabellingConfig,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        progress(1, 2);
        tokio::select! {
            permit = self.permits.acquire() => permit.unwrap().forget(),
            () = cancellation.cancelled() => {
                return Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::Cancelled));
            }
        }
        let generation = self.passes.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(LabellingOutcome {
            generation,
            labelled: 1,
            unchanged: false,
            chunks: 2,
            annotations: 1,
            matched_concepts: 1,
        })
    }
}

fn scope(source: &str) -> CorpusScope {
    CorpusScope {
        tenant_id: "tenant".into(),
        library_id: "library".into(),
        source_ids: vec![source.into()],
        facet_filters: Vec::new(),
    }
}

async fn settled(service: &LabellingService, ready: impl Fn(&LabellingJobDto) -> bool) {
    for _ in 0..1_000 {
        if service.status().jobs.first().is_some_and(&ready) {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("job did not settle: {:?}", service.status());
}

#[tokio::test]
async fn queued_requests_run_after_the_current_one_and_cancel_keeps_what_was_published() {
    let vocabulary = import_skos_json(
        r#"{"format":"procyon-skos-1","id":"topics","name":"Topics","concepts":[
            {"uri":"urn:harbour","prefLabels":{"en":"Harbour"},"altLabels":{},
             "definitions":{},"scopeNotes":{},"broader":[],"narrower":[],"related":[],
             "extensions":{}}]}"#,
    )
    .unwrap();
    let gate = Arc::new(Gate {
        permits: Semaphore::new(0),
        passes: AtomicU64::new(0),
    });
    let coordinator = CorpusThemeCoordinator::new(gate.clone());
    let service = LabellingService::default();
    let start = |source: &str| {
        service.start(coordinator.clone(), scope(source), vocabulary.clone());
    };
    start("one");
    start("two");
    settled(&service, |job| job.running && job.done == 1).await;

    gate.permits.add_permits(2);
    settled(&service, |job| !job.running).await;
    assert_eq!(service.status().jobs[0].published, 2);

    start("one");
    start("two");
    settled(&service, |job| job.running && job.done == 1).await;
    let _ = service.cancel(vocabulary.id.as_str());
    settled(&service, |job| !job.running).await;
    let job = service.status().jobs.remove(0);
    assert!(job.cancelled);
    assert_eq!((job.published, job.error), (2, None));
}
