use std::collections::VecDeque;

use async_trait::async_trait;
use sendril_llm::EndpointLocality;
use uuid::Uuid;

use super::*;

/// Replies from a queue, optionally cancelling a job after the first one.
#[derive(Default)]
struct FakeLlm {
    replies: Mutex<VecDeque<String>>,
    prompts: Mutex<Vec<String>>,
    cancel_after_first: Mutex<Option<(StanceService, String)>>,
}

impl FakeLlm {
    fn replying(replies: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.iter().map(|reply| (*reply).to_owned()).collect()),
            ..Self::default()
        })
    }

    fn calls(&self) -> usize {
        self.prompts.lock().expect("prompts").len()
    }
}

#[async_trait]
impl KnowledgeLlm for FakeLlm {
    fn generation_profile(&self, _id: Uuid) -> Result<GenerationProfile, LlmProfileError> {
        Ok(profile(EndpointLocality::Loopback))
    }

    async fn summary_context_window(
        &self,
        _id: Uuid,
        _cancellation: &CancellationToken,
    ) -> Result<(u32, bool), LlmProfileError> {
        Ok((8_192, true))
    }

    async fn supports_vision(&self, _id: Uuid, _cancellation: &CancellationToken) -> bool {
        false
    }

    async fn generate(
        &self,
        _id: Uuid,
        generation: LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<String, LlmProfileError> {
        self.prompts
            .lock()
            .expect("prompts")
            .push(generation.user_prompt);
        if let Some((service, vocabulary)) = self.cancel_after_first.lock().expect("cancel").take()
        {
            let _ = service.cancel(&vocabulary);
        }
        self.replies
            .lock()
            .expect("replies")
            .pop_front()
            .ok_or(LlmProfileError::NotFound)
            .and_then(|reply| match reply.as_str() {
                "blocked" => Err(LlmProfileError::PromptBlocked),
                _ => Ok(reply),
            })
    }
}

fn profile(locality: EndpointLocality) -> GenerationProfile {
    GenerationProfile {
        id: Uuid::from_u128(7),
        name: "Hosted".into(),
        model: "model-a".into(),
        ollama: false,
        maximum_answer_tokens: None,
        temperature: 0.7,
        locality,
        endpoint: "http://127.0.0.1:1".into(),
        redact_filenames: false,
    }
}

fn candidate(concept: &str, definition: &str, chunk: &str) -> StanceCandidate {
    StanceCandidate {
        concept: StanceConcept {
            uri: concept.into(),
            label: concept.into(),
            definition: definition.into(),
            scope_note: String::new(),
        },
        chunk_hash: chunk.into(),
        title: "A video".into(),
        text: "Passage with {label} braces".into(),
    }
}

const PROMOTES: &str =
    r#"{"stance":"promotes","confidence":0.9,"rationale":"It says \"rise up\"","target":null}"#;
const REFUTES: &str = "```json\n{\"stance\":\"refutes\",\"confidence\":0.8,\
\"rationale\":\"It calls this false\",\"target\":\"press\"}\n```";

async fn finished(service: &StanceService) -> StanceJobStatusDto {
    for _ in 0..500 {
        let status = service.status("v");
        if !status.running {
            return status;
        }
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    panic!("job did not finish");
}

async fn run(
    service: &StanceService,
    llm: &Arc<FakeLlm>,
    candidates: Vec<StanceCandidate>,
) -> StanceJobStatusDto {
    service
        .start(
            "v",
            candidates,
            llm.clone(),
            profile(EndpointLocality::Loopback),
        )
        .expect("starts");
    finished(service).await
}

fn service() -> (tempfile::TempDir, StanceService) {
    let directory = tempfile::tempdir().expect("temp dir");
    let service = StanceService::new(directory.path().join("stance.json"));
    (directory, service)
}

#[tokio::test]
async fn a_verdict_is_stored_and_survives_a_new_service() {
    let (directory, service) = service();
    let llm = FakeLlm::replying(&[PROMOTES, REFUTES]);
    let status = run(
        &service,
        &llm,
        vec![candidate("c1", "d", "h1"), candidate("c1", "d", "h2")],
    )
    .await;
    assert_eq!((status.done, status.failed, status.total), (2, 0, 2));
    let reopened = StanceService::new(directory.path().join("stance.json"));
    let verdicts = reopened.verdicts("v").expect("verdicts");
    assert_eq!(verdicts["c1"]["h1"].stance, Stance::Promotes);
    assert_eq!(verdicts["c1"]["h2"].stance, Stance::Refutes);
    assert_eq!(verdicts["c1"]["h2"].target.as_deref(), Some("press"));
    assert!(llm.prompts.lock().expect("prompts")[0].contains("Passage with {label} braces"));
}

#[tokio::test]
async fn only_a_changed_definition_is_verified_again() {
    let (_directory, service) = service();
    let first = FakeLlm::replying(&[PROMOTES, PROMOTES]);
    run(
        &service,
        &first,
        vec![candidate("c1", "old", "h1"), candidate("c2", "old", "h1")],
    )
    .await;
    let second = FakeLlm::replying(&[REFUTES]);
    let status = run(
        &service,
        &second,
        vec![candidate("c1", "new", "h1"), candidate("c2", "old", "h1")],
    )
    .await;
    assert_eq!((status.total, second.calls()), (1, 1));
    let verdicts = service.verdicts("v").expect("verdicts");
    assert_eq!(verdicts["c1"]["h1"].stance, Stance::Refutes);
    assert_eq!(verdicts["c2"]["h1"].stance, Stance::Promotes);
}

#[tokio::test]
async fn a_malformed_reply_is_retried_once_then_counted_as_failed() {
    let (_directory, service) = service();
    let llm = FakeLlm::replying(&["not json", PROMOTES, "no", r#"{"stance":"promotes"}"#]);
    let status = run(
        &service,
        &llm,
        vec![candidate("c1", "d", "h1"), candidate("c1", "d", "h2")],
    )
    .await;
    assert_eq!((status.done, status.failed, llm.calls()), (1, 1, 4));
}

#[tokio::test]
async fn cancelling_keeps_the_verdicts_already_stored() {
    let (_directory, service) = service();
    let llm = FakeLlm::replying(&[PROMOTES, REFUTES]);
    *llm.cancel_after_first.lock().expect("cancel") = Some((service.clone(), "v".into()));
    let status = run(
        &service,
        &llm,
        vec![candidate("c1", "d", "h1"), candidate("c1", "d", "h2")],
    )
    .await;
    assert!(status.cancelled);
    assert_eq!(llm.calls(), 1);
    assert_eq!(service.verdicts("v").expect("verdicts")["c1"].len(), 1);
}

#[tokio::test]
async fn a_provider_failure_stops_the_job_with_its_reason() {
    let (_directory, service) = service();
    let llm = FakeLlm::replying(&[]);
    let status = run(
        &service,
        &llm,
        vec![candidate("c1", "d", "h1"), candidate("c1", "d", "h2")],
    )
    .await;
    assert!(status.error.is_some());
    assert_eq!(llm.calls(), 1);
}

#[tokio::test]
async fn an_overruled_stance_is_kept_and_never_verified_again() {
    let (_directory, service) = service();
    run(
        &service,
        &FakeLlm::replying(&[PROMOTES]),
        vec![candidate("c1", "d", "h1")],
    )
    .await;
    service
        .overrule("v", "c1", "h1", Stance::NeutralReport)
        .expect("overrules");
    let later = FakeLlm::replying(&[REFUTES]);
    run(&service, &later, vec![candidate("c1", "changed", "h1")]).await;
    assert_eq!(later.calls(), 0);
    let verdict = service.verdicts("v").expect("verdicts")["c1"]["h1"].clone();
    assert_eq!(
        (verdict.stance, verdict.overruled),
        (Stance::NeutralReport, true)
    );
    assert!(matches!(
        service.overrule("v", "c1", "missing", Stance::Refutes),
        Err(KnowledgeError::NotFound)
    ));
}

#[test]
fn a_hosted_provider_needs_one_acknowledgement_per_vocabulary() {
    let (_directory, service) = service();
    let hosted = profile(EndpointLocality::Cloud);
    assert!(service.notice_required("v", &hosted, false).expect("check"));
    assert!(!service.notice_required("v", &hosted, true).expect("check"));
    assert!(!service.notice_required("v", &hosted, false).expect("check"));
    assert!(service.notice_required("w", &hosted, false).expect("check"));
    assert!(
        !service
            .notice_required("w", &profile(EndpointLocality::Loopback), false)
            .expect("check")
    );
}

#[tokio::test]
async fn a_refused_passage_does_not_block_the_ones_after_it() {
    let (_directory, service) = service();
    let llm = FakeLlm::replying(&["blocked", PROMOTES]);
    let status = run(
        &service,
        &llm,
        vec![candidate("c1", "d", "h1"), candidate("c1", "d", "h2")],
    )
    .await;
    assert_eq!((status.done, status.failed, status.error), (1, 1, None));
}

#[tokio::test]
async fn refusals_in_a_row_stop_the_job() {
    let (_directory, service) = service();
    let llm = FakeLlm::replying(&["blocked", "blocked", "blocked", PROMOTES]);
    let candidates = ["h1", "h2", "h3", "h4"]
        .map(|hash| candidate("c1", "d", hash))
        .to_vec();
    let status = run(&service, &llm, candidates).await;
    assert!(status.error.is_some());
    assert_eq!(llm.calls(), 3);
}

#[test]
fn a_damaged_verdict_file_is_set_aside() {
    let (directory, service) = service();
    std::fs::write(directory.path().join("stance.json"), "{").expect("write");
    assert!(service.verdicts("v").expect("reads").is_empty());
    assert!(directory.path().join("stance.json.corrupt").exists());
}
