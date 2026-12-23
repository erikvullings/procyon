use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use fm_semantic_components as core;

use super::SemanticComponentLifecycle;
use super::helpers::lifecycle_after_component_mutation;

struct TestPauseGuard {
    resumed: Arc<AtomicBool>,
}

impl core::IndexingPauseGuard for TestPauseGuard {}

impl Drop for TestPauseGuard {
    fn drop(&mut self) {
        self.resumed.store(true, Ordering::SeqCst);
    }
}

async fn assert_outcome_preserves_pause_and_resume(outcome: SemanticComponentLifecycle) {
    let resumed = Arc::new(AtomicBool::new(false));
    let paused: tokio::sync::Mutex<Option<Box<dyn core::IndexingPauseGuard>>> =
        tokio::sync::Mutex::new(Some(Box::new(TestPauseGuard {
            resumed: Arc::clone(&resumed),
        })));

    assert_eq!(
        lifecycle_after_component_mutation(&paused, outcome).await,
        SemanticComponentLifecycle::Paused
    );
    assert!(paused.lock().await.is_some());

    drop(paused.lock().await.take().expect("resume guard remains"));
    assert!(resumed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn install_outcome_preserves_pause_and_leaves_resume_available() {
    assert_outcome_preserves_pause_and_resume(SemanticComponentLifecycle::InstalledEnabled).await;
}

#[tokio::test]
async fn patch_outcome_preserves_pause_and_leaves_resume_available() {
    assert_outcome_preserves_pause_and_resume(SemanticComponentLifecycle::UpdateFailedRolledBack {
        failed_version: "1.2.2".to_owned(),
        active_version: "1.2.1".to_owned(),
    })
    .await;
}
