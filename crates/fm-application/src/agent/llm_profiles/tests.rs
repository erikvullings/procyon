//! Profile store, roles, consent, probing and generation tests.

use super::generation::tightest;
use super::*;
use async_trait::async_trait;
use fm_credentials::InMemoryCredentialStore;
use sendril_llm::bounded_model_ids;
use sendril_llm::{LlmProbeResponse, models_url, parse_streaming_chat};
use tempfile::tempdir;

fn conversation_with_a_call() -> Vec<Message> {
    let call = sendril_agent::ToolCallRecord {
        id: "c1".into(),
        name: "read_file".into(),
        arguments: json!({"path": "a.txt"}),
    };
    vec![
        Message::Assistant {
            text: "Let me look.\nTOOL {\"id\":\"c1\",\"name\":\"read_file\",\"arguments\":{\"path\":\"a.txt\"}}".into(),
            calls: vec![call.clone()],
            reasoning: None,
        },
        Message::result(&call, "alpha"),
        Message::Note("Go on.".into()),
    ]
}

struct FakeTransport {
    models: Option<Vec<String>>,
    response: LlmProbeResponse,
    captured: Mutex<Vec<LlmProbeRequest>>,
    limits: Mutex<LlmModelLimits>,
    /// Failures `generate_chat` returns, front first, before it starts succeeding.
    generate_failures: Mutex<std::collections::VecDeque<LlmError>>,
    generate_calls: std::sync::atomic::AtomicUsize,
    /// The tools each generation carried.
    generated_tools: Mutex<Vec<Vec<ToolSpec>>>,
    /// The prompt and the number of follow-up messages each generation carried.
    generated_prompts: Mutex<Vec<(String, usize)>>,
    /// Whether a generation offered the `echo` probe tool is answered with a call to it.
    script_tool_call: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl LlmProbeTransport for FakeTransport {
    async fn discover_model_limits(
        &self,
        request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<LlmModelLimits, sendril_llm::LlmError> {
        self.captured.lock().unwrap().push(request.clone());
        Ok(*self.limits.lock().unwrap())
    }

    async fn discover_models(
        &self,
        request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Option<Vec<String>>, sendril_llm::LlmError> {
        self.captured.lock().unwrap().push(request.clone());
        Ok(self.models.clone())
    }

    async fn stream_chat(
        &self,
        request: &LlmProbeRequest,
        cancellation: &CancellationToken,
    ) -> Result<LlmProbeResponse, sendril_llm::LlmError> {
        if cancellation.is_cancelled() {
            return Err(sendril_llm::LlmError::Cancelled);
        }
        self.captured.lock().unwrap().push(request.clone());
        Ok(self.response.clone())
    }

    async fn generate_chat(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        cancellation: &CancellationToken,
    ) -> Result<String, sendril_llm::LlmError> {
        if cancellation.is_cancelled() {
            return Err(sendril_llm::LlmError::Cancelled);
        }
        self.generated_tools
            .lock()
            .unwrap()
            .push(generation.tools.clone());
        self.generated_prompts
            .lock()
            .unwrap()
            .push((generation.user_prompt.clone(), generation.followups.len()));
        self.generate_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(failure) = self.generate_failures.lock().unwrap().pop_front() {
            return Err(failure);
        }
        self.captured.lock().unwrap().push(request.clone());
        if self
            .script_tool_call
            .load(std::sync::atomic::Ordering::Relaxed)
            && generation.tools.iter().any(|tool| tool.name == "echo")
        {
            return Ok(r#"TOOL {"tool":"echo","text":"ping"}"#.to_owned());
        }
        parse_streaming_chat(&self.response.body)
    }
}

fn service(
    policy: LlmHostPolicy,
) -> (
    LlmProfileService,
    Arc<InMemoryCredentialStore>,
    Arc<FakeTransport>,
) {
    let directory = tempdir().unwrap().keep();
    let credentials = Arc::new(InMemoryCredentialStore::new());
    let transport = Arc::new(FakeTransport {
        models: Some(vec!["model-a".to_owned()]),
        response: LlmProbeResponse {
            status: 200,
            body: b"data: {\"choices\":[{\"delta\":{\"content\":\"OK\"},\"finish_reason\":null}]}\n\ndata: [DONE]\n\n".to_vec(),
        },
        captured: Mutex::new(Vec::new()),
        limits: Mutex::new(LlmModelLimits {
            context_window: Some(128_000),
            maximum_answer_tokens: Some(32_000),
        }),
        generate_failures: Mutex::new(std::collections::VecDeque::new()),
        generate_calls: std::sync::atomic::AtomicUsize::new(0),
        generated_tools: Mutex::new(Vec::new()),
        generated_prompts: Mutex::new(Vec::new()),
        script_tool_call: std::sync::atomic::AtomicBool::new(false),
    });
    (
        LlmProfileService::new(
            SettingsStore::new(directory),
            credentials.clone(),
            transport.clone(),
            policy,
        )
        .unwrap(),
        credentials,
        transport,
    )
}

fn draft(preset: LlmPreset, base_url: &str) -> LlmProfileDraft {
    let mut draft = preset_draft(preset, "Test", base_url);
    draft.model = "model-a".to_owned();
    draft
}

#[test]
fn every_preset_has_safe_explicit_defaults() {
    let presets = LlmProfileService::presets();
    assert_eq!(presets.len(), 11);
    assert_eq!(presets[0].base_url, "http://127.0.0.1:11434");
    assert_eq!(presets[1].base_url, "http://127.0.0.1:1234");
    assert_eq!(presets[2].base_url, "http://127.0.0.1:8000");
    assert_eq!(presets[3].base_url, "http://127.0.0.1:30000");
    assert_eq!(presets[4].base_url, "http://127.0.0.1:8000");
    assert_eq!(presets[5].preset, LlmPreset::MlxServe);
    assert_eq!(presets[5].base_url, "http://127.0.0.1:11234");
    assert!(
        presets[5]
            .capabilities
            .contains(&LlmApiCapability::ModelDiscovery)
    );
    // Unsloth Studio is a local server on the Studio port; its API is the OpenAI-style one.
    assert_eq!(presets[6].preset, LlmPreset::Unsloth);
    assert_eq!(presets[6].base_url, "http://127.0.0.1:8888");
    assert_eq!(presets[6].name, "Unsloth Studio");
    assert!(
        !supports_reasoning_switch(LlmPreset::Unsloth),
        "the Studio server is not documented to take the thinking-off switches"
    );
    assert!(presets[7].redact_filenames);
    assert_eq!(presets[8].api_version.as_deref(), Some("2024-10-21"));

    // An image-only endpoint is a preset of its own, so the image role is one choice away.
    let qwen = presets
        .iter()
        .find(|preset| preset.preset == LlmPreset::QwenImage)
        .expect("Qwen-Image is offered as a preset");
    assert_eq!(qwen.base_url, "https://dashscope.aliyuncs.com/api/v1");
    assert_eq!(qwen.model, "qwen-image");
    assert_eq!(
        qwen.capabilities,
        std::collections::BTreeSet::from([LlmApiCapability::DashscopeTasks])
    );
    assert!(
        qwen.redact_filenames,
        "prompts leave the machine either way"
    );
}

#[test]
fn configured_generation_limits_have_hard_caps() {
    let mut profile = profile_from_draft(
        Uuid::nil(),
        draft(LlmPreset::Ollama, "http://127.0.0.1:11434"),
        None,
    );
    // No answer limit is the default and valid; a set one is bounded by the context window.
    assert!(validate_profile(&profile).is_ok());
    profile.advanced.context_window = MAX_GENERATION_CONTEXT_WINDOW;
    profile.advanced.maximum_answer_tokens = Some(MAX_GENERATION_CONTEXT_WINDOW);
    assert!(validate_profile(&profile).is_ok());
    profile.advanced.context_window += 1;
    assert!(matches!(
        validate_profile(&profile),
        Err(LlmProfileError::InvalidConfiguration)
    ));
    profile.advanced.context_window = 8_192;
    profile.advanced.maximum_answer_tokens = Some(8_193);
    assert!(matches!(
        validate_profile(&profile),
        Err(LlmProfileError::InvalidConfiguration)
    ));
    profile.advanced.maximum_answer_tokens = Some(0);
    assert!(matches!(
        validate_profile(&profile),
        Err(LlmProfileError::InvalidConfiguration)
    ));
}

#[tokio::test]
async fn draft_limit_discovery_uses_selected_model_without_persisting_it() {
    let (service, _credentials, transport) = service(LlmHostPolicy::desktop());
    let mut profile = draft(LlmPreset::MlxServe, "http://127.0.0.1:11234");
    profile.model = "selected".to_owned();
    profile.api_key = Some("draft-test-key".to_owned());
    let limits = service
        .discover_draft_model_limits(profile, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(limits.context_window, Some(128_000));
    assert_eq!(limits.maximum_answer_tokens, Some(32_000));
    let captured = transport.captured.lock().unwrap();
    assert_eq!(captured[0].model, "selected");
    assert_eq!(
        captured[0].api_key.as_deref(),
        Some("Bearer draft-test-key")
    );
    assert_eq!(captured[0].api_key_header, "authorization");
    let models = Url::parse(&models_url(&captured[0].url).unwrap()).unwrap();
    assert_eq!(models.path(), "/v1/models");
    drop(captured);
    let response = serde_json::to_string(&model_limits_to_dto(limits)).unwrap();
    assert!(!response.contains("draft-test-key"));
    assert!(service.list().unwrap().is_empty());
}

#[tokio::test]
async fn draft_limit_discovery_rejects_denied_host_before_using_credential() {
    let (service, _credentials, transport) = service(LlmHostPolicy::server([]));
    let mut profile = draft(LlmPreset::MlxServe, "http://127.0.0.1:11234");
    profile.api_key = Some("draft-test-key".to_owned());
    assert!(matches!(
        service
            .discover_draft_model_limits(profile, &CancellationToken::new())
            .await,
        Err(LlmProfileError::PolicyDenied)
    ));
    assert!(transport.captured.lock().unwrap().is_empty());
}

#[test]
fn discovered_model_ids_are_bounded_sorted_and_deduplicated() {
    let mut models = (0..300)
        .rev()
        .map(|index| format!("model-{index:03}"))
        .collect::<Vec<_>>();
    models.extend([
        "model-100".to_owned(),
        String::new(),
        " ".to_owned(),
        "x".repeat(513),
    ]);

    let bounded = bounded_model_ids(models);

    assert_eq!(bounded.len(), 256);
    assert_eq!(bounded.first().map(String::as_str), Some("model-000"));
    assert_eq!(bounded.last().map(String::as_str), Some("model-255"));
    assert_eq!(
        bounded
            .iter()
            .filter(|model| model.as_str() == "model-100")
            .count(),
        1
    );
}

#[test]
fn azure_uses_deployment_url_api_version_and_api_key_header() {
    let mut profile = profile_from_draft(
        Uuid::new_v4(),
        draft(LlmPreset::AzureOpenAi, "https://tenant.openai.azure.com"),
        None,
    );
    profile.deployment = Some("gpt 4".to_owned());
    profile.api_version = Some("2024-10-21".to_owned());
    let endpoint = normalize_endpoint(&profile.base_url).unwrap();
    assert_eq!(
        chat_completions_url(&profile, &endpoint).unwrap(),
        "https://tenant.openai.azure.com/openai/deployments/gpt%204/chat/completions?api-version=2024%2D10%2D21"
    );
}

#[test]
fn vendor_protocols_get_their_own_urls_and_key_headers() {
    let mut anthropic = draft(LlmPreset::OpenAiCompatible, "https://api.anthropic.com");
    anthropic.protocol = Some(sendril_llm::WireProtocol::AnthropicMessages);
    let anthropic = profile_from_draft(Uuid::new_v4(), anthropic, None);
    let endpoint = normalize_endpoint(&anthropic.base_url).unwrap();
    assert_eq!(
        chat_completions_url(&anthropic, &endpoint).unwrap(),
        "https://api.anthropic.com/v1/messages"
    );
    assert_eq!(api_key_header(&anthropic), "x-api-key");

    let mut responses = draft(LlmPreset::OpenAiCompatible, "https://api.openai.com/v1");
    responses.protocol = Some(sendril_llm::WireProtocol::OpenAiResponses);
    let responses = profile_from_draft(Uuid::new_v4(), responses, None);
    let endpoint = normalize_endpoint(&responses.base_url).unwrap();
    assert_eq!(
        chat_completions_url(&responses, &endpoint).unwrap(),
        "https://api.openai.com/v1/responses"
    );
    assert_eq!(api_key_header(&responses), "authorization");

    let mut gemini = draft(
        LlmPreset::OpenAiCompatible,
        "https://generativelanguage.googleapis.com",
    );
    // Left to the address, it names the protocol; a choice the person made is kept.
    let mut chosen = gemini.clone();
    chosen.protocol = Some(sendril_llm::WireProtocol::OpenAiChat);
    assert_eq!(
        profile_from_draft(Uuid::new_v4(), chosen, None).protocol,
        sendril_llm::WireProtocol::OpenAiChat
    );
    gemini.protocol = None;
    let mut gemini = profile_from_draft(Uuid::new_v4(), gemini, None);
    assert_eq!(gemini.protocol, sendril_llm::WireProtocol::Gemini);
    gemini.model = "gemini-2.5-pro".to_owned();
    let endpoint = normalize_endpoint(&gemini.base_url).unwrap();
    assert_eq!(
        chat_completions_url(&gemini, &endpoint).unwrap(),
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse"
    );
    assert_eq!(api_key_header(&gemini), "x-goog-api-key");
}

#[tokio::test]
async fn secret_is_only_persisted_in_credential_store_and_export_is_redacted() {
    let (service, credentials, _) = service(LlmHostPolicy::desktop());
    let mut draft = draft(LlmPreset::Ollama, "http://localhost:11434");
    draft.api_key = Some("super-secret-key".to_owned());
    let profile = service.create(draft).await.unwrap();
    let reference = profile.credential_ref.expect("credential ref");
    assert!(
        service
            .export_profile(profile.id)
            .unwrap()
            .credential_ref
            .is_none()
    );
    assert_eq!(
        credentials.resolve(&reference).await.unwrap().secret,
        SecretMaterial::password("super-secret-key")
    );
    let persisted =
        std::fs::read_to_string(service.settings.document_path::<LlmProfilesDocument>()).unwrap();
    assert!(!persisted.contains("super-secret-key"));
    let request = service.probe_request(&profile).await.unwrap();
    assert_eq!(request.api_key_header, "authorization");
    assert_eq!(request.api_key.as_deref(), Some("Bearer super-secret-key"));
    assert!(!format!("{request:?}").contains("super-secret-key"));
}

#[test]
fn version_one_profiles_migrate_without_inventing_consent() {
    let profile = profile_from_draft(
        Uuid::new_v4(),
        draft(LlmPreset::Ollama, "http://localhost:11434"),
        None,
    );
    let mut value = serde_json::to_value(LlmProfilesDocument {
        schema_version: 1,
        discovery: discovery::DiscoveryState::default(),
        active_profile_id: None,
        profiles: vec![profile],
        roles: LlmRoles::default(),
    })
    .unwrap();
    let legacy = value["profiles"][0].as_object_mut().unwrap();
    legacy.remove("capabilities");
    legacy.remove("redactFilenames");
    legacy.remove("consentedHost");

    let migrated = LlmProfilesDocument::migrate(value, 1).unwrap();
    let document: LlmProfilesDocument = serde_json::from_value(migrated).unwrap();

    document.validate().unwrap();
    assert_eq!(document.schema_version, PROFILE_SCHEMA_VERSION);
    assert_eq!(document.active_profile_id, None);
    assert_eq!(document.profiles[0].consented_host, None);
    assert!(
        document.profiles[0]
            .capabilities
            .contains(&LlmApiCapability::ChatCompletions)
    );
}

#[test]
fn version_two_profiles_migrate_without_changing_profile_order() {
    let first = profile_from_draft(
        Uuid::new_v4(),
        draft(LlmPreset::Ollama, "http://localhost:11434"),
        None,
    );
    let mut second = first.clone();
    second.id = Uuid::new_v4();
    second.name = "Second".to_owned();
    let mut value = serde_json::to_value(LlmProfilesDocument {
        schema_version: 2,
        discovery: discovery::DiscoveryState::default(),
        active_profile_id: None,
        profiles: vec![first.clone(), second.clone()],
        roles: LlmRoles::default(),
    })
    .unwrap();
    value.as_object_mut().unwrap().remove("activeProfileId");

    let migrated = LlmProfilesDocument::migrate(value, 2).unwrap();
    let document: LlmProfilesDocument = serde_json::from_value(migrated).unwrap();

    document.validate().unwrap();
    assert_eq!(document.active_profile_id, None);
    assert_eq!(document.profiles, vec![first, second]);
}

#[tokio::test]
async fn activating_a_profile_makes_it_the_shared_default() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let first = service
        .create(draft(LlmPreset::Ollama, "http://localhost:11434"))
        .await
        .unwrap();
    let mut second_draft = draft(LlmPreset::Ollama, "http://localhost:11434");
    second_draft.name = "Second".to_owned();
    let second = service.create(second_draft).await.unwrap();

    assert_eq!(service.list().unwrap()[0].id, first.id);
    service.activate(second.id, false).unwrap();
    assert_eq!(service.list().unwrap()[0].id, second.id);
}

#[test]
fn version_four_active_profile_migrates_to_chat_and_embeddings_roles() {
    let profile = profile_from_draft(
        Uuid::new_v4(),
        draft(LlmPreset::Ollama, "http://localhost:11434"),
        None,
    );
    let mut value = serde_json::to_value(LlmProfilesDocument {
        schema_version: 4,
        discovery: discovery::DiscoveryState::default(),
        active_profile_id: Some(profile.id),
        profiles: vec![profile.clone()],
        roles: LlmRoles::default(),
    })
    .unwrap();
    value.as_object_mut().unwrap().remove("roles");

    let migrated = LlmProfilesDocument::migrate(value, 4).unwrap();
    let document: LlmProfilesDocument = serde_json::from_value(migrated).unwrap();

    document.validate().unwrap();
    let expected = RoleAssignment {
        profile_id: profile.id,
        model: profile.model.clone(),
        allow_cloud: false,
        thinking: ThinkingEffort::Auto,
    };
    assert_eq!(document.roles.chat, Some(expected.clone()));
    assert_eq!(document.roles.embeddings, Some(expected));
}

#[test]
fn version_five_turns_only_the_old_default_answer_cap_into_no_cap() {
    let mut default_capped = profile_from_draft(
        Uuid::new_v4(),
        draft(LlmPreset::Ollama, "http://localhost:11434"),
        None,
    );
    default_capped.advanced.maximum_answer_tokens = Some(1_024);
    let mut chosen = default_capped.clone();
    chosen.id = Uuid::new_v4();
    chosen.advanced.maximum_answer_tokens = Some(4_000);
    let value = serde_json::to_value(LlmProfilesDocument {
        schema_version: 5,
        discovery: discovery::DiscoveryState::default(),
        active_profile_id: None,
        profiles: vec![default_capped, chosen],
        roles: LlmRoles::default(),
    })
    .unwrap();

    let migrated = LlmProfilesDocument::migrate(value, 5).unwrap();
    let document: LlmProfilesDocument = serde_json::from_value(migrated).unwrap();

    document.validate().unwrap();
    let caps: Vec<Option<u32>> = document
        .profiles
        .iter()
        .map(|profile| profile.advanced.maximum_answer_tokens)
        .collect();
    assert_eq!(caps, [None, Some(4_000)]);
}

#[test]
fn version_four_without_active_profile_migrates_to_unassigned_roles() {
    let profile = profile_from_draft(
        Uuid::new_v4(),
        draft(LlmPreset::Ollama, "http://localhost:11434"),
        None,
    );
    let mut value = serde_json::to_value(LlmProfilesDocument {
        schema_version: 4,
        discovery: discovery::DiscoveryState::default(),
        active_profile_id: None,
        profiles: vec![profile],
        roles: LlmRoles::default(),
    })
    .unwrap();
    value.as_object_mut().unwrap().remove("roles");

    let migrated = LlmProfilesDocument::migrate(value, 4).unwrap();
    let document: LlmProfilesDocument = serde_json::from_value(migrated).unwrap();

    assert_eq!(document.roles, LlmRoles::default());
}

#[tokio::test]
async fn cloud_embeddings_role_requires_the_allow_cloud_flag() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(
            LlmPreset::OpenAiCompatible,
            "https://api.example.test",
        ))
        .await
        .unwrap();
    service
        .grant_endpoint_consent(profile.id)
        .expect("consent for the saved cloud host");

    let blocked = service.set_role(
        LlmRole::Embeddings,
        Some(RoleAssignmentInput {
            profile_id: profile.id,
            model: "embed-model".to_owned(),
            allow_cloud: false,
            thinking: None,
        }),
    );
    assert_eq!(blocked, Err(LlmProfileError::CloudEmbeddingNotAllowed));

    service
        .set_role(
            LlmRole::Embeddings,
            Some(RoleAssignmentInput {
                profile_id: profile.id,
                model: "embed-model".to_owned(),
                allow_cloud: true,
                thinking: None,
            }),
        )
        .unwrap();
    let resolved = service.resolve_role(LlmRole::Embeddings).unwrap();
    assert_eq!(resolved.model, "embed-model");
    assert_eq!(resolved.profile.id, profile.id);
}

/// Creates one endpoint with a key, ready to be assigned to a role.
async fn endpoint(service: &LlmProfileService, preset: LlmPreset, base_url: &str) -> LlmProfile {
    let mut draft = draft(preset, base_url);
    draft.api_key = Some("sk-test-key".to_owned());
    service.create(draft).await.expect("created")
}

#[tokio::test]
async fn an_image_endpoint_uses_the_contract_its_capabilities_claim() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let local = endpoint(&service, LlmPreset::Vllm, "http://127.0.0.1:8000").await;
    service
        .set_role(
            LlmRole::Image,
            Some(RoleAssignmentInput {
                profile_id: local.id,
                model: "flux".to_owned(),
                allow_cloud: false,
                thinking: None,
            }),
        )
        .unwrap();
    let request = service.image_request(LlmRole::Image).await.unwrap();
    assert_eq!(request.api, ImageApiStyle::OpenAiImages);
    assert_eq!(request.url, "http://127.0.0.1:8000/v1/images/generations");

    // A Model Studio endpoint (qwen-image) says so, and then both URLs are its own: the task is
    // submitted to the synthesis route and polled under the task route.
    let mut draft = draft(
        LlmPreset::ModelStudio,
        "https://dashscope.aliyuncs.com/api/v1",
    );
    draft.capabilities = std::collections::BTreeSet::from([LlmApiCapability::DashscopeTasks]);
    draft.api_key = Some("sk-test-key".to_owned());
    let studio = service.create(draft).await.expect("created");
    service
        .grant_endpoint_consent(studio.id)
        .expect("consented");
    service
        .set_role(
            LlmRole::Image,
            Some(RoleAssignmentInput {
                profile_id: studio.id,
                model: "qwen-image".to_owned(),
                allow_cloud: true,
                thinking: None,
            }),
        )
        .unwrap();
    let request = service.image_request(LlmRole::Image).await.unwrap();
    assert_eq!(
        request.api,
        ImageApiStyle::DashscopeTasks {
            task_url_prefix: "https://dashscope.aliyuncs.com/api/v1/tasks".to_owned(),
        }
    );
    assert_eq!(
        request.url,
        "https://dashscope.aliyuncs.com/api/v1/services/aigc/text2image/image-synthesis"
    );
    assert_eq!(
        request.timeout,
        Duration::from_secs(crate::agent::image_generation::MIN_IMAGE_TIMEOUT_SECONDS),
        "a queued task needs far more time than a chat reply"
    );
}

#[tokio::test]
async fn an_image_only_endpoint_serves_images_and_refuses_the_chat_role() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let mut draft = draft(
        LlmPreset::ModelStudio,
        "https://dashscope.aliyuncs.com/api/v1",
    );
    draft.capabilities = std::collections::BTreeSet::from([LlmApiCapability::DashscopeTasks]);
    draft.api_key = Some("sk-test-key".to_owned());
    let studio = service.create(draft).await.expect("created");
    service
        .grant_endpoint_consent(studio.id)
        .expect("consented");

    // The same endpoint cannot answer both roles; the chat role needs the completions API.
    assert_eq!(
        service.set_role(
            LlmRole::Chat,
            Some(RoleAssignmentInput {
                profile_id: studio.id,
                model: "qwen-plus".to_owned(),
                allow_cloud: true,
                thinking: None,
            }),
        ),
        Err(LlmProfileError::InvalidConfiguration)
    );
    service
        .set_role(
            LlmRole::Image,
            Some(RoleAssignmentInput {
                profile_id: studio.id,
                model: "qwen-image".to_owned(),
                allow_cloud: true,
                thinking: None,
            }),
        )
        .unwrap();
    assert_eq!(
        service
            .image_request(LlmRole::Image)
            .await
            .expect("image endpoint")
            .model,
        "qwen-image"
    );
}

#[tokio::test]
async fn a_task_api_endpoint_typed_by_its_origin_still_reaches_the_versioned_routes() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    // The person typed the origin rather than the versioned prefix the preset carries.
    let mut draft = draft(
        LlmPreset::OpenAiCompatible,
        "https://dashscope.aliyuncs.com",
    );
    draft.capabilities = std::collections::BTreeSet::from([LlmApiCapability::DashscopeTasks]);
    draft.api_key = Some("sk-test-key".to_owned());
    let profile = service.create(draft).await.expect("created");
    service
        .grant_endpoint_consent(profile.id)
        .expect("consented");
    service
        .set_role(
            LlmRole::Image,
            Some(RoleAssignmentInput {
                profile_id: profile.id,
                model: "wan2.5-t2i-preview".to_owned(),
                allow_cloud: true,
                thinking: None,
            }),
        )
        .unwrap();
    let request = service.image_request(LlmRole::Image).await.unwrap();
    assert_eq!(
        request.url,
        "https://dashscope.aliyuncs.com/api/v1/services/aigc/text2image/image-synthesis"
    );
    let ImageApiStyle::DashscopeTasks { task_url_prefix } = request.api else {
        panic!("the capability selects the task API");
    };
    assert_eq!(
        task_url_prefix,
        "https://dashscope.aliyuncs.com/api/v1/tasks"
    );
}

#[tokio::test]
async fn the_image_role_is_a_binding_of_its_own() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let chat = endpoint(&service, LlmPreset::Ollama, "http://127.0.0.1:11434").await;
    let image = endpoint(&service, LlmPreset::Vllm, "http://127.0.0.1:8000").await;
    service
        .set_role(
            LlmRole::Chat,
            Some(RoleAssignmentInput {
                profile_id: chat.id,
                model: "chat-model".to_owned(),
                allow_cloud: false,
                thinking: None,
            }),
        )
        .unwrap();
    service
        .set_role(
            LlmRole::Image,
            Some(RoleAssignmentInput {
                profile_id: image.id,
                model: "image-model".to_owned(),
                allow_cloud: false,
                thinking: None,
            }),
        )
        .unwrap();
    let roles = service.roles().unwrap();
    assert_eq!(roles.chat.expect("chat").profile_id, chat.id);
    assert_eq!(roles.image.expect("image").profile_id, image.id);
    assert!(
        roles.embeddings.is_none(),
        "assigning the image role leaves the others alone"
    );
    let request = service.image_request(LlmRole::Image).await.unwrap();
    assert_eq!(
        request.model, "image-model",
        "the role's model wins over the one saved on the profile"
    );

    // Removing the endpoint leaves the role unassigned rather than dangling.
    service
        .delete(image.id, OrphanCredentialDisposition::Retain)
        .await
        .unwrap();
    assert!(service.roles().unwrap().image.is_none());
    assert_eq!(
        service
            .image_request(LlmRole::Image)
            .await
            .expect_err("unassigned"),
        LlmProfileError::RoleNotAssigned
    );
    assert_eq!(
        service
            .image_request(LlmRole::Chat)
            .await
            .expect_err("not an image role"),
        LlmProfileError::InvalidConfiguration,
        "only the image role has an images endpoint"
    );
}

#[tokio::test]
async fn a_cloud_image_endpoint_needs_the_cloud_flag_and_the_saved_consent() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let profile = endpoint(
        &service,
        LlmPreset::OpenAiCompatible,
        "https://api.example.test",
    )
    .await;
    let input = |allow_cloud| RoleAssignmentInput {
        profile_id: profile.id,
        model: "image-model".to_owned(),
        allow_cloud,
        thinking: None,
    };
    assert_eq!(
        service.set_role(LlmRole::Image, Some(input(false))),
        Err(LlmProfileError::CloudImageNotAllowed)
    );
    service
        .set_role(LlmRole::Image, Some(input(true)))
        .expect("the person allowed cloud use for this role");
    assert_eq!(
        service
            .image_request(LlmRole::Image)
            .await
            .expect_err("no consent yet"),
        LlmProfileError::ConsentRequired("api.example.test".to_owned()),
        "the pane never prompts; consent lives in Settings"
    );
    service.grant_endpoint_consent(profile.id).expect("consent");
    let request = service.image_request(LlmRole::Image).await.unwrap();
    assert_eq!(
        request.url,
        "https://api.example.test/v1/images/generations"
    );
}

#[tokio::test]
async fn an_image_request_addresses_the_images_endpoint_within_a_long_enough_window() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let profile = endpoint(&service, LlmPreset::Ollama, "http://127.0.0.1:11434/v1").await;
    assert_eq!(
        profile.advanced.timeout_seconds, 30,
        "the profile keeps the chat timeout"
    );
    service
        .set_role(
            LlmRole::Image,
            Some(RoleAssignmentInput {
                profile_id: profile.id,
                model: "image-model".to_owned(),
                allow_cloud: false,
                thinking: None,
            }),
        )
        .unwrap();
    let request = service.image_request(LlmRole::Image).await.unwrap();
    assert_eq!(
        request.url, "http://127.0.0.1:11434/v1/images/generations",
        "a base url that already names /v1 is not doubled"
    );
    assert_eq!(request.api_key.as_deref(), Some("Bearer sk-test-key"));
    assert_eq!(request.api_key_header, "authorization");
    assert!(
        request.timeout
            >= Duration::from_secs(crate::agent::image_generation::MIN_IMAGE_TIMEOUT_SECONDS),
        "a batch outlives a chat reply"
    );
    assert!(
        !format!("{request:?}").contains("sk-test-key"),
        "the key is not a debug field"
    );
}

#[tokio::test]
async fn an_azure_image_request_addresses_its_deployment() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let mut profile_draft = draft(LlmPreset::AzureOpenAi, "https://example.openai.azure.com");
    profile_draft.deployment = Some("flux".to_owned());
    profile_draft.api_key = Some("sk-test-key".to_owned());
    let profile = service.create(profile_draft).await.expect("created");
    service
        .set_role(
            LlmRole::Image,
            Some(RoleAssignmentInput {
                profile_id: profile.id,
                model: "flux".to_owned(),
                allow_cloud: true,
                thinking: None,
            }),
        )
        .unwrap();
    service.grant_endpoint_consent(profile.id).expect("consent");
    let request = service.image_request(LlmRole::Image).await.unwrap();
    assert_eq!(
        request.url,
        "https://example.openai.azure.com/openai/deployments/flux/images/generations?api-version=2024%2D10%2D21"
    );
    assert_eq!(request.api_key.as_deref(), Some("sk-test-key"));
    assert_eq!(request.api_key_header, "api-key");
}

#[tokio::test]
async fn cloud_chat_role_needs_consent_for_the_saved_host() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(
            LlmPreset::OpenAiCompatible,
            "https://api.example.test",
        ))
        .await
        .unwrap();
    service
        .set_role(
            LlmRole::Chat,
            Some(RoleAssignmentInput {
                profile_id: profile.id,
                model: profile.model.clone(),
                allow_cloud: false,
                thinking: None,
            }),
        )
        .unwrap();

    assert_eq!(
        service.resolve_role(LlmRole::Chat),
        Err(LlmProfileError::ConsentRequired(
            "api.example.test".to_owned()
        ))
    );
    service.grant_endpoint_consent(profile.id).unwrap();
    assert_eq!(
        service.resolve_role(LlmRole::Chat).unwrap().profile.id,
        profile.id
    );
}

#[tokio::test]
async fn local_chat_role_needs_no_consent_and_unset_role_is_reported() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    assert_eq!(
        service.resolve_role(LlmRole::Chat),
        Err(LlmProfileError::RoleNotAssigned)
    );
    let profile = service
        .create(draft(LlmPreset::Ollama, "http://localhost:11434"))
        .await
        .unwrap();
    service
        .set_role(
            LlmRole::Chat,
            Some(RoleAssignmentInput {
                profile_id: profile.id,
                model: profile.model.clone(),
                allow_cloud: false,
                thinking: None,
            }),
        )
        .unwrap();
    assert_eq!(
        service.resolve_role(LlmRole::Chat).unwrap().profile.id,
        profile.id
    );
}

#[tokio::test]
async fn the_chat_roles_default_thinking_effort_is_kept_when_a_save_names_none() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::Ollama, "http://localhost:11434"))
        .await
        .unwrap();
    let input = |thinking| RoleAssignmentInput {
        profile_id: profile.id,
        model: profile.model.clone(),
        allow_cloud: false,
        thinking,
    };
    service
        .set_role(LlmRole::Chat, Some(input(Some(ThinkingEffort::High))))
        .unwrap();
    // `/model` switches the model without naming an effort.
    service.set_role(LlmRole::Chat, Some(input(None))).unwrap();
    assert_eq!(
        service.resolve_role(LlmRole::Chat).unwrap().thinking,
        ThinkingEffort::High
    );
    service
        .set_role(LlmRole::Chat, Some(input(Some(ThinkingEffort::Off))))
        .unwrap();
    assert_eq!(
        service.resolve_role(LlmRole::Chat).unwrap().thinking,
        ThinkingEffort::Off
    );
}

#[test]
fn a_conversation_choice_wins_and_background_calls_stay_auto() {
    let high = ThinkingEffort::High;
    assert_eq!(
        ThinkingRequest::Background.effort(high),
        ThinkingEffort::Auto
    );
    assert_eq!(ThinkingRequest::Conversation(None).effort(high), high);
    assert_eq!(
        ThinkingRequest::Conversation(Some(ThinkingEffort::Low)).effort(high),
        ThinkingEffort::Low
    );
}

#[test]
fn thinking_attempts_match_each_kind_of_endpoint() {
    let profile = |preset: LlmPreset, model: &str| {
        let mut profile =
            profile_from_draft(Uuid::new_v4(), draft(preset, "http://127.0.0.1:8000"), None);
        profile.model = model.to_owned();
        profile
    };
    let effort = ThinkingAttempt::effort;
    let ollama = ThinkingAttempt::ollama;
    // Ollama: a level for gpt-oss, a boolean for the rest, and off as the way back.
    assert_eq!(
        thinking_attempts(
            &profile(LlmPreset::Ollama, "gpt-oss:20b"),
            ThinkingEffort::High
        ),
        [ollama(OllamaThink::Level("high")), ollama(OllamaThink::Off)]
    );
    assert_eq!(
        thinking_attempts(&profile(LlmPreset::Ollama, "qwen3:8b"), ThinkingEffort::Low),
        [ollama(OllamaThink::On), ollama(OllamaThink::Off)]
    );
    assert_eq!(
        thinking_attempts(
            &profile(LlmPreset::Ollama, "qwen3:8b"),
            ThinkingEffort::Auto
        ),
        [ollama(OllamaThink::Off)]
    );
    // Local OpenAI-compatible servers: a level, else nothing; off is the learned switch.
    assert_eq!(
        thinking_attempts(&profile(LlmPreset::LmStudio, "m"), ThinkingEffort::Medium),
        [effort("medium"), ThinkingAttempt::PLAIN]
    );
    assert_eq!(
        thinking_attempts(&profile(LlmPreset::Vllm, "m"), ThinkingEffort::Off)[0],
        ThinkingAttempt::switch(ReasoningSwitch::Both)
    );
    // Cloud and generic endpoints: nothing for auto; off goes from `none` down to nothing.
    assert_eq!(
        thinking_attempts(
            &profile(LlmPreset::OpenAiCompatible, "m"),
            ThinkingEffort::Auto
        ),
        [ThinkingAttempt::PLAIN]
    );
    assert_eq!(
        thinking_attempts(&profile(LlmPreset::AzureOpenAi, "m"), ThinkingEffort::Off),
        [
            effort("none"),
            effort("minimal"),
            effort("low"),
            ThinkingAttempt::PLAIN
        ]
    );
    assert_eq!(
        thinking_attempts(
            &profile(LlmPreset::OpenAiCompatible, "m"),
            ThinkingEffort::High
        ),
        [effort("high"), ThinkingAttempt::PLAIN]
    );
}

#[test]
fn listed_models_are_asked_the_way_their_chat_template_expects() {
    let profile = |preset: LlmPreset, model: &str| {
        let mut profile =
            profile_from_draft(Uuid::new_v4(), draft(preset, "http://127.0.0.1:8000"), None);
        profile.model = model.to_owned();
        profile
    };
    let first = |preset, model, effort| thinking_attempts(&profile(preset, model), effort)[0];
    // Qwen3.8 (and ThinkingCap on it): its highest level is `xhigh`; `high` would fail.
    let qwen = first(
        LlmPreset::Omlx,
        "ThinkingCap-Qwen3.8-27B-MLX-4bit-DWQ",
        ThinkingEffort::High,
    );
    assert_eq!(qwen.effort, Some("xhigh"));
    assert_eq!(qwen.template, Some(("enable_thinking", true)));
    // Locally, Auto keeps thinking off through the template switch, with no effort.
    let auto = first(
        LlmPreset::Omlx,
        "Qwen3.8-Flash-Next-oQ4e-mtp",
        ThinkingEffort::Auto,
    );
    assert_eq!(auto.template, Some(("enable_thinking", false)));
    assert_eq!(auto.effort, None);
    // Gemma 4 only switches; Inkling only takes an effort, and `none` is its least.
    let gemma = first(
        LlmPreset::Omlx,
        "gemma-4-26B-A4B-it-QAT-MLX-4bit",
        ThinkingEffort::Low,
    );
    assert_eq!(
        (gemma.template, gemma.effort),
        (Some(("enable_thinking", true)), None)
    );
    let inkling = first(
        LlmPreset::Omlx,
        "Inkling-2-Mini-oQ4e-mtp",
        ThinkingEffort::Off,
    );
    assert_eq!((inkling.template, inkling.effort), (None, Some("none")));
    // Every listed attempt ends with one that asks nothing.
    assert_eq!(
        thinking_attempts(
            &profile(LlmPreset::Omlx, "Inkling-2-Mini"),
            ThinkingEffort::High
        ),
        [ThinkingAttempt::effort("high"), ThinkingAttempt::PLAIN]
    );
    // A family member without its own entry: the family switch with a level to try, then the
    // switch alone.
    assert_eq!(
        thinking_attempts(
            &profile(LlmPreset::Omlx, "Qwen3.6-35B-A3B"),
            ThinkingEffort::High
        ),
        [
            ThinkingAttempt {
                effort: Some("high"),
                template: Some(("enable_thinking", true)),
                ..ThinkingAttempt::PLAIN
            },
            ThinkingAttempt {
                template: Some(("enable_thinking", true)),
                ..ThinkingAttempt::PLAIN
            },
            ThinkingAttempt::PLAIN
        ]
    );
    // On Ollama a model that never thinks is not asked to.
    assert_eq!(
        thinking_attempts(
            &profile(LlmPreset::Ollama, "llama3.2:3b"),
            ThinkingEffort::High
        ),
        [ThinkingAttempt::ollama(OllamaThink::Off)]
    );
}

/// How one generation asked to think: its effort and its template switch.
type AskedThinking = (Option<&'static str>, Option<(&'static str, bool)>);

/// Serves a chat template for every model and records how each generation asked to think.
struct TemplateTransport {
    template: Mutex<String>,
    template_reads: std::sync::atomic::AtomicUsize,
    attempts: Mutex<Vec<AskedThinking>>,
}

#[async_trait]
impl LlmProbeTransport for TemplateTransport {
    async fn chat_template(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Option<String>, sendril_llm::LlmError> {
        self.template_reads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Some(self.template.lock().unwrap().clone()))
    }

    async fn discover_models(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Option<Vec<String>>, sendril_llm::LlmError> {
        Ok(None)
    }

    async fn stream_chat(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<LlmProbeResponse, sendril_llm::LlmError> {
        Err(sendril_llm::LlmError::Transport)
    }

    async fn generate_chat(
        &self,
        _request: &LlmProbeRequest,
        _generation: &LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<String, sendril_llm::LlmError> {
        Err(sendril_llm::LlmError::Transport)
    }

    async fn generate_chat_adaptive(
        &self,
        request: &LlmProbeRequest,
        _generation: &LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, sendril_llm::LlmError> {
        self.attempts
            .lock()
            .unwrap()
            .push((request.reasoning_effort, request.template_switch));
        Ok(ChatOutcome::Generated {
            calls: Vec::new(),
            reasoning: None,
            finish: sendril_agent::FinishReason::Stop,
            text: "fine".into(),
            reasoning_seen: false,
            usage: None,
        })
    }
}

/// A Dirk-like template: a switch, and efforts none/low/high only (medium raises).
const DIRK_LIKE: &str = "{%- set e = reasoning_effort|default('high') %}{%- if e not in ('none', 'low', 'high') %}{{- raise_exception('no ' ~ e) }}{%- endif %}{%- if enable_thinking is undefined or enable_thinking is true %}[{{ e }}]<think>{%- else %}<think></think>{%- endif %}";

#[tokio::test]
async fn an_omlx_models_template_is_read_once_learned_and_kept_until_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let transport = Arc::new(TemplateTransport {
        template: Mutex::new(DIRK_LIKE.to_owned()),
        template_reads: std::sync::atomic::AtomicUsize::new(0),
        attempts: Mutex::new(Vec::new()),
    });
    let open = |transport: Arc<TemplateTransport>| {
        LlmProfileService::new(
            SettingsStore::new(dir.path()),
            Arc::new(InMemoryCredentialStore::new()),
            transport,
            LlmHostPolicy::desktop(),
        )
        .unwrap()
    };
    let service = open(transport.clone());
    let mut omlx = draft(LlmPreset::Omlx, "http://127.0.0.1:8000");
    // A Qwen3.8 model: the list would send `medium`, which this template refuses.
    omlx.model = "Dirk-Qwen3.8-27B".into();
    let profile = service.create(omlx).await.unwrap();
    let cancel = CancellationToken::new();
    let ask = |effort| LlmChatGeneration {
        thinking: ThinkingRequest::Conversation(Some(effort)),
        ..tiny_generation()
    };
    service
        .generate(profile.id, ask(ThinkingEffort::High), &cancel)
        .await
        .unwrap();
    service
        .generate(profile.id, ask(ThinkingEffort::Medium), &cancel)
        .await
        .unwrap();
    let reads = |transport: &TemplateTransport| {
        transport
            .template_reads
            .load(std::sync::atomic::Ordering::SeqCst)
    };
    assert_eq!(reads(&transport), 1, "once per session");
    assert_eq!(
        *transport.attempts.lock().unwrap(),
        [
            (Some("high"), Some(("enable_thinking", true))),
            // No medium in this template: the switch alone, never a refused value.
            (None, Some(("enable_thinking", true))),
        ]
    );

    // Settings shows it came from the template, with an entry for the curated list.
    service
        .set_role(
            LlmRole::Chat,
            Some(RoleAssignmentInput {
                profile_id: profile.id,
                model: "Dirk-Qwen3.8-27B".into(),
                allow_cloud: false,
                thinking: None,
            }),
        )
        .unwrap();
    let support = service
        .roles_dto()
        .unwrap()
        .chat
        .unwrap()
        .thinking_support
        .unwrap();
    assert_eq!(
        support.origin,
        fm_transport_dto::ThinkingOriginDto::Template
    );
    let learned_at = support.learned_at.clone().unwrap();
    let entry: serde_json::Value = serde_json::from_str(&support.list_entry.unwrap()).unwrap();
    assert_eq!(entry["match"][0], "dirk-qwen3.8-27b");
    assert_eq!(entry["levels"]["high"], "high");

    // A new session reads the template again; unchanged, it keeps what was learned.
    let later = open(transport.clone());
    later
        .generate(profile.id, ask(ThinkingEffort::Low), &cancel)
        .await
        .unwrap();
    assert_eq!(reads(&transport), 2);
    let same = later
        .roles_dto()
        .unwrap()
        .chat
        .unwrap()
        .thinking_support
        .unwrap();
    assert_eq!(same.learned_at.as_deref(), Some(learned_at.as_str()));

    // A changed template is learned anew.
    *transport.template.lock().unwrap() = DIRK_LIKE.replace("'high')", "'low')");
    let after = open(transport.clone());
    after
        .generate(profile.id, ask(ThinkingEffort::Low), &cancel)
        .await
        .unwrap();
    let learned = after
        .learned_thinking
        .get("http://127.0.0.1:8000", "Dirk-Qwen3.8-27B")
        .unwrap();
    assert_eq!(
        learned.template_sha256,
        crate::agent::model_thinking::learned::template_hash(&transport.template.lock().unwrap())
    );
}

/// Accepts only the listed `reasoning_effort` values (and none at all), like a strict server.
struct EffortTransport {
    accepted: Vec<Option<&'static str>>,
    attempts: Mutex<Vec<(Option<&'static str>, Duration)>>,
}

#[async_trait]
impl LlmProbeTransport for EffortTransport {
    async fn discover_models(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Option<Vec<String>>, sendril_llm::LlmError> {
        Ok(None)
    }

    async fn stream_chat(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<LlmProbeResponse, sendril_llm::LlmError> {
        Err(sendril_llm::LlmError::Transport)
    }

    async fn generate_chat(
        &self,
        _request: &LlmProbeRequest,
        _generation: &LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<String, sendril_llm::LlmError> {
        Err(sendril_llm::LlmError::Transport)
    }

    async fn generate_chat_adaptive(
        &self,
        request: &LlmProbeRequest,
        _generation: &LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, sendril_llm::LlmError> {
        self.attempts
            .lock()
            .unwrap()
            .push((request.reasoning_effort, request.timeout));
        if self.accepted.contains(&request.reasoning_effort) {
            Ok(ChatOutcome::Generated {
                calls: Vec::new(),
                reasoning: None,
                finish: sendril_agent::FinishReason::Stop,
                text: "fine".into(),
                reasoning_seen: false,
                usage: None,
            })
        } else {
            Ok(ChatOutcome::Rejected)
        }
    }
}

/// A model that cannot stop reasoning: everything it writes arrives as reasoning, the content is
/// empty.
struct ReasoningOnlyTransport {
    reasoning: &'static str,
}

#[async_trait]
impl LlmProbeTransport for ReasoningOnlyTransport {
    async fn discover_models(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Option<Vec<String>>, sendril_llm::LlmError> {
        Ok(None)
    }

    async fn stream_chat(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<LlmProbeResponse, sendril_llm::LlmError> {
        Err(sendril_llm::LlmError::Transport)
    }

    async fn generate_chat(
        &self,
        _request: &LlmProbeRequest,
        _generation: &LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<String, sendril_llm::LlmError> {
        Err(sendril_llm::LlmError::Transport)
    }

    async fn generate_chat_adaptive(
        &self,
        _request: &LlmProbeRequest,
        _generation: &LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, sendril_llm::LlmError> {
        Ok(ChatOutcome::Generated {
            calls: Vec::new(),
            reasoning: Some(sendril_agent::Reasoning {
                text: self.reasoning.into(),
                provider_payload: None,
            }),
            finish: sendril_agent::FinishReason::Stop,
            text: String::new(),
            reasoning_seen: true,
            usage: None,
        })
    }
}

#[tokio::test]
async fn a_reply_that_is_only_reasoning_is_read_as_the_reply_once_asking_plainer_does_not_help() {
    let service = LlmProfileService::new(
        SettingsStore::new(tempdir().unwrap().keep()),
        Arc::new(InMemoryCredentialStore::new()),
        Arc::new(ReasoningOnlyTransport {
            reasoning: "We need to list the folder.",
        }),
        LlmHostPolicy::desktop(),
    )
    .unwrap();
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    let reply = service
        .generate(profile.id, tiny_generation(), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(reply, "We need to list the folder.");
}

#[tokio::test]
async fn an_effort_the_endpoint_refuses_falls_back_and_the_accepted_one_goes_first() {
    let transport = Arc::new(EffortTransport {
        accepted: vec![Some("minimal"), None],
        attempts: Mutex::new(Vec::new()),
    });
    let service = LlmProfileService::new(
        SettingsStore::new(tempdir().unwrap().keep()),
        Arc::new(InMemoryCredentialStore::new()),
        transport.clone(),
        LlmHostPolicy::desktop(),
    )
    .unwrap();
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    let off = LlmChatGeneration {
        thinking: ThinkingRequest::Conversation(Some(ThinkingEffort::Off)),
        ..tiny_generation()
    };
    let cancel = CancellationToken::new();
    service
        .generate(profile.id, off.clone(), &cancel)
        .await
        .unwrap();
    let tried = |transport: &EffortTransport| -> Vec<Option<&'static str>> {
        transport
            .attempts
            .lock()
            .unwrap()
            .iter()
            .map(|(effort, _)| *effort)
            .collect()
    };
    assert_eq!(tried(&transport), [Some("none"), Some("minimal")]);
    transport.attempts.lock().unwrap().clear();
    service.generate(profile.id, off, &cancel).await.unwrap();
    assert_eq!(tried(&transport), [Some("minimal")]);

    // A level the model does not take ends with a request that asks nothing, and waits as long
    // between chunks as for the first one.
    transport.attempts.lock().unwrap().clear();
    let high = LlmChatGeneration {
        thinking: ThinkingRequest::Conversation(Some(ThinkingEffort::High)),
        ..tiny_generation()
    };
    service.generate(profile.id, high, &cancel).await.unwrap();
    let attempts = transport.attempts.lock().unwrap().clone();
    assert_eq!(
        attempts
            .iter()
            .map(|(effort, _)| *effort)
            .collect::<Vec<_>>(),
        [Some("high"), None]
    );
    assert!(
        attempts
            .iter()
            .all(|(_, timeout)| *timeout >= FIRST_REPLY_MIN_WAIT)
    );

    // A background call asks nothing.
    transport.attempts.lock().unwrap().clear();
    service
        .generate(profile.id, tiny_generation(), &cancel)
        .await
        .unwrap();
    assert_eq!(tried(&transport), [None]);
}

#[test]
fn endpoint_classification_is_local_for_loopback_and_private_lan_only() {
    for url in [
        "http://localhost:11434",
        "http://127.0.0.1:1234",
        "http://[::1]:8000",
        "http://192.168.1.20:8000",
        "http://10.0.0.5",
        "http://172.20.1.1",
        "http://169.254.10.1",
        "http://[fd00::1]:8000",
        "http://[fe80::1]:8000",
    ] {
        assert_eq!(
            classify_endpoint(url),
            Ok(EndpointLocality::Loopback),
            "{url}"
        );
    }
    for url in [
        "https://api.example.test",
        "http://printer.local",
        "http://172.32.0.1",
        "https://8.8.8.8",
        "http://[2001:db8::1]",
    ] {
        assert_eq!(classify_endpoint(url), Ok(EndpointLocality::Cloud), "{url}");
    }
    assert!(classify_endpoint("not a url").is_err());
}

#[test]
fn server_policy_keeps_private_lan_under_the_host_allow_list() {
    let policy = LlmHostPolicy::server(["192.168.1.20".to_owned()]);
    let lan = normalize_endpoint("http://192.168.1.20:8000").unwrap();
    let other_lan = normalize_endpoint("http://192.168.1.21:8000").unwrap();
    let loopback = normalize_endpoint("http://127.0.0.1:8000").unwrap();

    assert!(policy.permits(&lan));
    assert!(!policy.permits(&other_lan));
    assert!(!policy.permits(&loopback));
}

#[test]
fn the_loopback_opt_in_opens_the_loopback_branch_and_nothing_else() {
    let policy = LlmHostPolicy::server_with_loopback(["192.168.1.20".to_owned()], true);
    // A model served on the machine itself is now reachable, by name as well as by address.
    for url in [
        "http://127.0.0.1:11234",
        "http://localhost:11434",
        "http://[::1]:8000",
    ] {
        let endpoint = normalize_endpoint(url).unwrap();
        assert!(policy.permits(&endpoint), "{url} should be reachable");
    }
    // The rest of the server posture is untouched: a LAN address still needs listing, and an
    // address outside the list - local-looking or not - still stays out.
    assert!(policy.permits(&normalize_endpoint("http://192.168.1.20:8000").unwrap()));
    assert!(!policy.permits(&normalize_endpoint("http://192.168.1.21:8000").unwrap()));
    assert!(!policy.permits(&normalize_endpoint("https://api.example.test").unwrap()));
}

#[test]
fn dangling_role_is_pruned_without_losing_the_profile_document() {
    let profile = profile_from_draft(
        Uuid::new_v4(),
        draft(LlmPreset::Ollama, "http://localhost:11434"),
        None,
    );
    let mut document = LlmProfilesDocument {
        schema_version: PROFILE_SCHEMA_VERSION,
        discovery: discovery::DiscoveryState::default(),
        active_profile_id: Some(profile.id),
        profiles: vec![profile.clone()],
        roles: LlmRoles {
            image: None,
            chat: Some(RoleAssignment {
                profile_id: Uuid::new_v4(),
                model: "gone".to_owned(),
                allow_cloud: false,
                thinking: ThinkingEffort::Auto,
            }),
            embeddings: None,
            vision: None,
        },
    };

    document.validate().unwrap();
    document.prune_dangling_roles();

    document.validate().unwrap();
    assert_eq!(document.roles.chat, None);
    assert_eq!(document.profiles, vec![profile]);
}

#[tokio::test]
async fn host_change_invalidates_role_consent() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(
            LlmPreset::OpenAiCompatible,
            "https://api.example.test",
        ))
        .await
        .unwrap();
    service
        .set_role(
            LlmRole::Chat,
            Some(RoleAssignmentInput {
                profile_id: profile.id,
                model: profile.model.clone(),
                allow_cloud: false,
                thinking: None,
            }),
        )
        .unwrap();
    service.grant_endpoint_consent(profile.id).unwrap();

    let mut changed = draft(LlmPreset::OpenAiCompatible, "https://other.example.test");
    changed.name = profile.name.clone();
    service.update(profile.id, changed).await.unwrap();

    assert_eq!(
        service.resolve_role(LlmRole::Chat),
        Err(LlmProfileError::ConsentRequired(
            "other.example.test".to_owned()
        ))
    );
}

#[tokio::test]
async fn host_change_invalidates_cloud_consent() {
    let (service, _, _) = service(LlmHostPolicy::server([
        "one.example".to_owned(),
        "two.example".to_owned(),
    ]));
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "https://one.example"))
        .await
        .unwrap();
    assert!(matches!(
        service.activate(profile.id, false),
        Err(LlmProfileError::ConsentRequired(host)) if host == "one.example"
    ));
    assert_eq!(
        service
            .activate(profile.id, true)
            .unwrap()
            .consented_host
            .as_deref(),
        Some("https://one.example")
    );
    let changed = service
        .update(
            profile.id,
            draft(LlmPreset::OpenAiCompatible, "https://two.example"),
        )
        .await
        .unwrap();
    assert_eq!(changed.consented_host, None);
}

#[tokio::test]
async fn changing_a_cloud_endpoint_path_or_port_invalidates_consent() {
    let (service, _, _) = service(LlmHostPolicy::server(["one.example".to_owned()]));
    let profile = service
        .create(draft(
            LlmPreset::OpenAiCompatible,
            "https://one.example:8443/first",
        ))
        .await
        .unwrap();
    assert_eq!(
        service
            .activate(profile.id, true)
            .unwrap()
            .consented_host
            .as_deref(),
        Some("https://one.example:8443/first")
    );
    let changed_path = service
        .update(
            profile.id,
            draft(
                LlmPreset::OpenAiCompatible,
                "https://one.example:8443/second",
            ),
        )
        .await
        .unwrap();
    assert_eq!(changed_path.consented_host, None);
    let changed_port = service
        .update(
            profile.id,
            draft(
                LlmPreset::OpenAiCompatible,
                "https://one.example:9443/second",
            ),
        )
        .await
        .unwrap();
    assert_eq!(changed_port.consented_host, None);
}

#[test]
fn legacy_consent_survives_only_for_the_current_configured_host() {
    let mut profile = profile_from_draft(
        Uuid::new_v4(),
        draft(
            LlmPreset::OpenAiCompatible,
            "https://one.example:8443/current",
        ),
        None,
    );
    profile.consented_host = Some("one.example".into());
    let value = serde_json::to_value(LlmProfilesDocument {
        schema_version: 3,
        discovery: discovery::DiscoveryState::default(),
        active_profile_id: Some(profile.id),
        profiles: vec![profile],
        roles: LlmRoles::default(),
    })
    .unwrap();
    let migrated = LlmProfilesDocument::migrate(value, 3).unwrap();
    let document: LlmProfilesDocument = serde_json::from_value(migrated).unwrap();
    document.validate().unwrap();
    assert_eq!(document.active_profile_id, Some(document.profiles[0].id));
    assert_eq!(
        document.profiles[0].consented_host.as_deref(),
        Some("https://one.example:8443/current")
    );

    let mut value = serde_json::to_value(document).unwrap();
    value["schemaVersion"] = Value::from(3);
    value["profiles"][0]["consentedHost"] = Value::String("elsewhere.example".into());
    let migrated = LlmProfilesDocument::migrate(value, 3).unwrap();
    let document: LlmProfilesDocument = serde_json::from_value(migrated).unwrap();
    assert_eq!(document.profiles[0].consented_host, None);
}

#[tokio::test]
async fn server_policy_blocks_loopback_and_unlisted_cloud_hosts() {
    let (service, _, _) = service(LlmHostPolicy::server(["allowed.example".to_owned()]));
    let local = service
        .create(draft(LlmPreset::Ollama, "http://127.0.0.1:11434"))
        .await
        .unwrap();
    assert_eq!(
        service
            .test(local.id, &CancellationToken::new())
            .await
            .unwrap()
            .category,
        Some(LlmTestErrorCategory::PolicyDenied)
    );
    let cloud = service
        .create(draft(
            LlmPreset::OpenAiCompatible,
            "https://metadata.invalid",
        ))
        .await
        .unwrap();
    assert_eq!(
        service
            .test(cloud.id, &CancellationToken::new())
            .await
            .unwrap()
            .category,
        Some(LlmTestErrorCategory::PolicyDenied)
    );
}

#[tokio::test]
async fn the_loopback_opt_in_lets_a_server_reach_a_model_on_its_own_machine() {
    let (service, _, _) = service(LlmHostPolicy::server_with_loopback([], true));
    let local = service
        .create(draft(LlmPreset::Ollama, "http://127.0.0.1:11434"))
        .await
        .unwrap();
    let result = service
        .test(local.id, &CancellationToken::new())
        .await
        .unwrap();
    // Whether anything answers on that port is the network's business now; the gate no longer
    // refuses the request before it leaves, which is what the opt-in is for.
    assert_ne!(result.category, Some(LlmTestErrorCategory::PolicyDenied));
}

#[tokio::test]
async fn https_requirement_is_reported_as_a_normalized_tls_failure() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let mut insecure = draft(LlmPreset::OpenAiCompatible, "http://example.test");
    insecure.advanced.tls_policy = LlmTlsPolicy::RequireHttps;
    let profile = service.create(insecure).await.unwrap();

    let result = service
        .test(profile.id, &CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(result.category, Some(LlmTestErrorCategory::Tls));
    assert!(!result.success);
}

#[tokio::test]
async fn test_validates_model_and_stream_without_retaining_content() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::Ollama, "http://localhost:11434"))
        .await
        .unwrap();
    let result = service
        .test(profile.id, &CancellationToken::new())
        .await
        .unwrap();
    assert!(result.success);
    assert_eq!(result.model_available, Some(true));
    assert_eq!(result.available_models, Some(vec!["model-a".to_owned()]));
    let captured = transport.captured.lock().unwrap();
    assert!(
        captured
            .iter()
            .all(|request| !request.url.contains(TEST_PROMPT))
    );
}

#[tokio::test]
async fn test_returns_discovered_models_when_the_configured_model_is_unavailable() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let mut profile = draft(LlmPreset::Ollama, "http://localhost:11434");
    profile.model = "missing-model".to_owned();
    let profile = service.create(profile).await.unwrap();

    let result = service
        .test(profile.id, &CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(
        result.category,
        Some(LlmTestErrorCategory::ModelUnavailable)
    );
    assert_eq!(result.model_available, Some(false));
    assert_eq!(result.available_models, Some(vec!["model-a".to_owned()]));
}

#[tokio::test]
async fn model_discovery_does_not_send_a_chat_probe() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::Ollama, "http://localhost:11434"))
        .await
        .unwrap();

    let models = service
        .discover_models(profile.id, &CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(models, vec!["model-a".to_owned()]);
    let captured = transport.captured.lock().unwrap();
    assert_eq!(captured.len(), 1);
    assert!(captured[0].url.ends_with("/v1/chat/completions"));
}

#[tokio::test]
async fn draft_model_discovery_accepts_an_empty_model_without_persisting_a_profile() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let mut profile = draft(LlmPreset::Ollama, "http://localhost:11434");
    profile.model.clear();
    profile.api_key = Some("draft-secret".to_owned());

    let models = service
        .discover_draft_models(profile, &CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(models, vec!["model-a".to_owned()]);
    assert!(service.list().unwrap().is_empty());
    let captured = transport.captured.lock().unwrap();
    assert_eq!(captured.len(), 1);
    assert!(captured[0].url.ends_with("/v1/chat/completions"));
    assert_eq!(captured[0].api_key.as_deref(), Some("Bearer draft-secret"));
}

#[tokio::test]
async fn summary_context_respects_advertised_caps_and_requires_ollama_report() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let mut ollama_draft = draft(LlmPreset::Ollama, "http://localhost:11434");
    ollama_draft.advanced.context_window = 8_192;
    let profile = service.create(ollama_draft).await.unwrap();
    let cancellation = CancellationToken::new();
    transport.limits.lock().unwrap().context_window = Some(4_096);
    assert_eq!(
        service
            .summary_context_window(profile.id, &cancellation)
            .await
            .unwrap(),
        (4_096, true)
    );
    transport.limits.lock().unwrap().context_window = None;
    assert!(matches!(
        service
            .summary_context_window(profile.id, &cancellation)
            .await,
        Err(LlmProfileError::InvalidConfiguration)
    ));

    let remote = service
        .create(draft(LlmPreset::OpenAiCompatible, "https://models.example"))
        .await
        .unwrap();
    service.activate(remote.id, true).unwrap();
    assert_eq!(
        service
            .summary_context_window(remote.id, &cancellation)
            .await
            .unwrap(),
        (remote.advanced.context_window, false)
    );
}

#[tokio::test]
async fn cancellation_and_explicit_orphan_deletion_are_enforced() {
    let (service, credentials, _) = service(LlmHostPolicy::desktop());
    let mut draft = draft(LlmPreset::Ollama, "http://localhost:11434");
    draft.api_key = Some("key".to_owned());
    let profile = service.create(draft).await.unwrap();
    let reference = profile.credential_ref.unwrap();
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert_eq!(
        service
            .test(profile.id, &cancellation)
            .await
            .unwrap()
            .category,
        Some(LlmTestErrorCategory::Cancelled)
    );
    service
        .delete(profile.id, OrphanCredentialDisposition::Delete)
        .await
        .unwrap();
    assert!(credentials.resolve(&reference).await.is_err());
}

#[tokio::test]
async fn generation_requires_cloud_consent_and_returns_only_stream_content() {
    let (service, _, _) = service(LlmHostPolicy::server(["allowed.example".to_owned()]));
    let profile = service
        .create(draft(
            LlmPreset::OpenAiCompatible,
            "https://allowed.example",
        ))
        .await
        .unwrap();
    let generation = LlmChatGeneration {
        followups: Vec::new(),
        tools: Vec::new(),
        system_prompt: "Summarize grounded evidence.".into(),
        user_prompt: "Evidence".into(),
        images: Vec::new(),
        maximum_tokens: Some(512),
        context_window: None,
        temperature: Some(0.1),
        reply: ReplyFormat::Text,
        thinking: crate::agent::llm_profiles::ThinkingRequest::Background,
    };
    assert!(matches!(
        service
            .generate(
                profile.id,
                generation.clone(),
                &CancellationToken::new()
            )
            .await,
        Err(LlmProfileError::ConsentRequired(host)) if host == "allowed.example"
    ));
    service.activate(profile.id, true).unwrap();

    assert_eq!(
        service
            .generate(profile.id, generation, &CancellationToken::new())
            .await
            .unwrap(),
        "OK"
    );
}

#[tokio::test]
async fn streamed_generation_reports_the_answer_through_the_callback() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    let mut seen = Vec::new();
    let answer = service
        .generate_streamed(
            profile.id,
            tiny_generation(),
            &CancellationToken::new(),
            &mut |fragment: &str| seen.push(fragment.to_owned()),
        )
        .await
        .unwrap();
    assert_eq!(answer, "OK");
    assert_eq!(seen, vec!["OK".to_owned()]);
}

#[tokio::test]
async fn an_endpoint_without_native_tools_reads_the_exchanges_as_text() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    let generation = LlmChatGeneration {
        tools: vec![ToolSpec {
            name: "read_file".into(),
            description: "Reads.".into(),
            schema: json!({"type": "object"}),
        }],
        followups: conversation_with_a_call(),
        ..tiny_generation()
    };
    service
        .generate_streamed(
            profile.id,
            generation,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .await
        .unwrap();
    let prompts = transport.generated_prompts.lock().unwrap();
    let (prompt, followups) = &prompts[0];
    assert_eq!(*followups, 0);
    assert!(prompt.contains("Assistant: Let me look."), "{prompt}");
    assert!(prompt.contains("Tool result:\nalpha"), "{prompt}");
    assert!(transport.generated_tools.lock().unwrap()[0].is_empty());
}

#[test]
fn the_tightest_of_two_optional_limits_wins() {
    assert_eq!(tightest(None, Some(5)), Some(5));
    assert_eq!(tightest(Some(9), Some(5)), Some(5));
    assert_eq!(tightest(None, None), None);
}

fn tiny_generation() -> LlmChatGeneration {
    LlmChatGeneration {
        followups: Vec::new(),
        tools: Vec::new(),
        system_prompt: "Answer.".into(),
        user_prompt: "Question".into(),
        images: Vec::new(),
        maximum_tokens: Some(16),
        context_window: None,
        temperature: Some(0.0),
        reply: ReplyFormat::Text,
        thinking: crate::agent::llm_profiles::ThinkingRequest::Background,
    }
}

/// Runs the probe the way the background task does and waits for it.
async fn probe(service: &LlmProfileService, id: Uuid) -> bool {
    let model = service.profile(id).unwrap().model;
    service.probe_tool_calling(id, &model).await
}

#[tokio::test]
async fn tools_reach_the_endpoint_only_after_the_probe_found_the_model_takes_them() {
    let tool = || ToolSpec {
        name: "read_file".into(),
        description: "reads".into(),
        schema: json!({"type": "object"}),
    };
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    let generate = || async {
        service
            .generate(
                profile.id,
                LlmChatGeneration {
                    followups: Vec::new(),
                    tools: vec![tool()],
                    ..tiny_generation()
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap();
    };

    // Before any probe answered, tools use the text protocol.
    generate().await;
    // The fake endpoint answers the probe with a tool call.
    transport
        .script_tool_call
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(probe(&service, profile.id).await);
    generate().await;

    let seen = transport.generated_tools.lock().unwrap();
    assert!(
        seen.iter()
            .any(|tools| tools.iter().any(|t| t.name == "echo"))
    );
    assert!(seen[0].is_empty());
    assert_eq!(seen.last().unwrap(), &vec![tool()]);
    assert_eq!(
        service.profile(profile.id).unwrap().tool_calling,
        Some(ToolCallingProbe {
            model: profile.model.clone(),
            supported: true
        })
    );
}

#[tokio::test]
async fn a_model_that_answers_the_probe_in_text_is_recorded_as_not_taking_tools() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();

    assert!(probe(&service, profile.id).await);

    assert_eq!(
        service
            .profile(profile.id)
            .unwrap()
            .tool_calling
            .map(|p| p.supported),
        Some(false)
    );
    assert!(
        !service
            .generation_profile(profile.id)
            .unwrap()
            .takes_native_tools()
    );
    drop(transport);
}

#[tokio::test]
async fn an_unreachable_endpoint_records_nothing() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    transport
        .generate_failures
        .lock()
        .unwrap()
        .push_back(LlmError::Transport);

    assert!(!probe(&service, profile.id).await);
    assert_eq!(service.profile(profile.id).unwrap().tool_calling, None);
}

#[tokio::test]
async fn the_answer_is_kept_until_the_endpoint_or_model_changes() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    transport
        .script_tool_call
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    assert!(probe(&service, profile.id).await);

    let mut same = draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000");
    same.name = "Renamed".into();
    let kept = service.update(profile.id, same).await.unwrap();
    assert!(kept.tool_calling.is_some());

    let other = draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:9000");
    let reset = service.update(profile.id, other).await.unwrap();
    assert_eq!(reset.tool_calling, None);
}

#[tokio::test]
async fn a_timeout_while_the_model_loads_is_retried_once() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    transport
        .generate_failures
        .lock()
        .unwrap()
        .push_back(LlmError::Timeout);

    let answer = service
        .generate(profile.id, tiny_generation(), &CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(answer, "OK");
    assert_eq!(
        transport
            .generate_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        2
    );
}

#[tokio::test]
async fn timeouts_are_retried_only_once_and_other_failures_not_at_all() {
    let (service, _, transport) = service(LlmHostPolicy::desktop());
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    {
        let mut failures = transport.generate_failures.lock().unwrap();
        failures.push_back(LlmError::Timeout);
        failures.push_back(LlmError::Timeout);
    }
    let error = service
        .generate(profile.id, tiny_generation(), &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(error, LlmProfileError::Timeout));
    assert_eq!(
        transport
            .generate_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        2
    );

    transport
        .generate_failures
        .lock()
        .unwrap()
        .push_back(LlmError::ModelUnavailable);
    let error = service
        .generate(profile.id, tiny_generation(), &CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(error, LlmProfileError::ModelUnavailable));
    assert_eq!(
        transport
            .generate_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        3
    );
}

/// Accepts only the listed switches (others are rejected like a strict server would) and says
/// whether the model reasoned anyway.
struct SwitchTransport {
    accepted: Vec<ReasoningSwitch>,
    reasons_anyway: bool,
    attempts: Mutex<Vec<ReasoningSwitch>>,
}

#[async_trait]
impl LlmProbeTransport for SwitchTransport {
    async fn discover_models(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Option<Vec<String>>, sendril_llm::LlmError> {
        Ok(None)
    }

    async fn stream_chat(
        &self,
        _request: &LlmProbeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<LlmProbeResponse, sendril_llm::LlmError> {
        Err(sendril_llm::LlmError::Transport)
    }

    async fn generate_chat(
        &self,
        _request: &LlmProbeRequest,
        _generation: &LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<String, sendril_llm::LlmError> {
        Err(sendril_llm::LlmError::Transport)
    }

    async fn generate_chat_adaptive(
        &self,
        request: &LlmProbeRequest,
        _generation: &LlmChatGeneration,
        _cancellation: &CancellationToken,
    ) -> Result<ChatOutcome, sendril_llm::LlmError> {
        self.attempts.lock().unwrap().push(request.reasoning_switch);
        if self.accepted.contains(&request.reasoning_switch) {
            Ok(ChatOutcome::Generated {
                calls: Vec::new(),
                reasoning: None,
                finish: sendril_agent::FinishReason::Stop,
                text: "{}".into(),
                reasoning_seen: self.reasons_anyway
                    && request.reasoning_switch != ReasoningSwitch::Plain,
                usage: None,
            })
        } else {
            Ok(ChatOutcome::Rejected)
        }
    }
}

fn switch_service(transport: Arc<SwitchTransport>) -> LlmProfileService {
    LlmProfileService::new(
        SettingsStore::new(tempdir().unwrap().keep()),
        Arc::new(InMemoryCredentialStore::new()),
        transport,
        LlmHostPolicy::desktop(),
    )
    .unwrap()
}

#[tokio::test]
async fn the_accepted_thinking_switch_is_learned_and_tried_first_next_time() {
    let transport = Arc::new(SwitchTransport {
        accepted: vec![ReasoningSwitch::EffortNone, ReasoningSwitch::Plain],
        reasons_anyway: false,
        attempts: Mutex::new(Vec::new()),
    });
    let service = switch_service(transport.clone());
    let profile = service
        .create(draft(LlmPreset::LmStudio, "http://127.0.0.1:1234"))
        .await
        .unwrap();
    let cancel = CancellationToken::new();

    service
        .generate(profile.id, tiny_generation(), &cancel)
        .await
        .unwrap();
    assert_eq!(
        *transport.attempts.lock().unwrap(),
        [
            ReasoningSwitch::Both,
            ReasoningSwitch::TemplateKwargs,
            ReasoningSwitch::EffortNone
        ]
    );

    transport.attempts.lock().unwrap().clear();
    service
        .generate(profile.id, tiny_generation(), &cancel)
        .await
        .unwrap();
    assert_eq!(
        *transport.attempts.lock().unwrap(),
        [ReasoningSwitch::EffortNone]
    );
    assert_eq!(
        service.profile(profile.id).unwrap().reasoning_switch,
        Some(ReasoningSwitch::EffortNone)
    );

    // Changing the model forgets what was learned for the old one.
    let mut changed = draft(LlmPreset::LmStudio, "http://127.0.0.1:1234");
    changed.model = "other-model".into();
    let updated = service.update(profile.id, changed).await.unwrap();
    assert_eq!(updated.reasoning_switch, None);
}

#[tokio::test]
async fn a_switch_the_model_ignores_is_dropped_for_the_next_request() {
    let transport = Arc::new(SwitchTransport {
        accepted: ReasoningSwitch::LADDER.to_vec(),
        reasons_anyway: true,
        attempts: Mutex::new(Vec::new()),
    });
    let service = switch_service(transport.clone());
    let profile = service
        .create(draft(LlmPreset::Omlx, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    service
        .generate(profile.id, tiny_generation(), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        service.profile(profile.id).unwrap().reasoning_switch,
        Some(ReasoningSwitch::Plain)
    );
}

#[tokio::test]
async fn cloud_style_profiles_never_receive_thinking_parameters() {
    let transport = Arc::new(SwitchTransport {
        accepted: vec![ReasoningSwitch::Plain],
        reasons_anyway: false,
        attempts: Mutex::new(Vec::new()),
    });
    let service = switch_service(transport.clone());
    let profile = service
        .create(draft(LlmPreset::OpenAiCompatible, "http://127.0.0.1:8000"))
        .await
        .unwrap();
    service
        .generate(profile.id, tiny_generation(), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        *transport.attempts.lock().unwrap(),
        [ReasoningSwitch::Plain]
    );
}

#[tokio::test]
async fn the_vision_role_takes_only_a_profile_that_looks_at_images() {
    let (service, _, _) = service(LlmHostPolicy::desktop());
    let mut blind = draft(LlmPreset::Omlx, "http://127.0.0.1:8001/v1");
    blind
        .capabilities
        .retain(|capability| *capability != LlmApiCapability::Vision);
    let mut sighted = blind.clone();
    sighted.name = "sighted".to_owned();
    sighted.capabilities.extend([LlmApiCapability::Vision]);
    let blind = service.create(blind).await.unwrap().id;
    let sighted = service.create(sighted).await.unwrap().id;
    let assign = |profile_id| {
        service.set_role(
            LlmRole::Vision,
            Some(RoleAssignmentInput {
                profile_id,
                model: "model-a".to_owned(),
                allow_cloud: false,
                thinking: None,
            }),
        )
    };
    assert!(assign(blind).is_err());
    assign(sighted).unwrap();
    assert!(service.role_accepts_images(LlmRole::Vision).unwrap());
}

#[test]
fn a_tool_dialect_is_one_of_the_built_in_ones() {
    let with = |dialect: &str| {
        let mut draft = draft(LlmPreset::Ollama, "http://127.0.0.1:11434");
        draft.tool_dialect = Some(dialect.to_owned());
        store::profile_from_draft(Uuid::new_v4(), draft, None)
    };
    assert_eq!(with("canonical").tool_dialect, None);
    assert!(store::validate_profile(&with("qwen-code")).is_ok());
    assert!(store::validate_profile(&with("nope")).is_err());
}
