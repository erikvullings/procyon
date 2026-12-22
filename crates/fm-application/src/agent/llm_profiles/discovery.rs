//! First-run discovery uses only predefined loopback model-list requests.

use super::*;
use fm_transport_dto::{DetectedLlmServerDto, LlmDiscoveryChoiceDto, LlmDiscoveryStatusDto};

use sendril_llm::{LOCAL_SERVERS, LocalServer};

const PROBE_TIMEOUT: Duration = sendril_llm::LOCAL_PROBE_TIMEOUT;

/// The servers of `sendril_llm::LOCAL_SERVERS` the app offers on first run.
fn presets() -> Vec<LocalServer<'static>> {
    LOCAL_SERVERS
        .iter()
        .filter(|server| {
            matches!(
                server.kind,
                LlmPreset::Ollama | LlmPreset::LmStudio | LlmPreset::Omlx
            )
        })
        .copied()
        .collect()
}

pub(super) fn preset_defaults(kind: LlmPreset) -> Option<(LlmPreset, &'static str, &'static str)> {
    presets()
        .into_iter()
        .find(|preset| preset.kind == kind)
        .map(|preset| (preset.kind, preset.name, preset.base_url))
}

/// The address to ask, when the server runs here and the policy permits asking it.
fn probe_url(preset: &LocalServer<'_>, os: &str, policy: &LlmHostPolicy) -> Option<Url> {
    if !preset.runs_on(os) {
        return None;
    }
    let endpoint = normalize_endpoint(preset.base_url).ok()?;
    let mut url = Url::parse(&endpoint.base_url).ok()?;
    // Numeric loopback addresses avoid DNS and hosts-file resolution altogether.
    if !matches!(url.host(), Some(Host::Ipv4(_) | Host::Ipv6(_)))
        || !endpoint.loopback
        || !policy.permits(&endpoint)
        || !preset.path.starts_with('/')
    {
        return None;
    }
    url.set_path(preset.path);
    Some(url)
}

fn result(preset: &LocalServer<'_>, body: &[u8]) -> Option<DetectedLlmServerDto> {
    Some(DetectedLlmServerDto {
        preset: preset_to_dto(preset.kind),
        name: preset.name.to_owned(),
        base_url: preset.base_url.to_owned(),
        models: preset.models_in(body)?,
    })
}

async fn detect(
    presets: &[LocalServer<'_>],
    os: &str,
    policy: &LlmHostPolicy,
    transport: &dyn LlmProbeTransport,
) -> Vec<DetectedLlmServerDto> {
    let cancellation = CancellationToken::new();
    let results = futures::future::join_all(presets.iter().map(|preset| async {
        let url = probe_url(preset, os, policy)?;
        let body = transport
            .probe_local(url.as_str(), PROBE_TIMEOUT, &cancellation)
            .await?;
        result(preset, &body)
    }))
    .await;
    results.into_iter().flatten().collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum DiscoveryState {
    #[default]
    Pending,
    Skipped,
    Complete,
}

impl LlmProfileService {
    pub(crate) fn discovery_status(&self) -> Result<LlmDiscoveryStatusDto, LlmProfileError> {
        let document = self.lock()?;
        Ok(LlmDiscoveryStatusDto {
            loopback_available: self.host_policy.allow_loopback,
            first_run_pending: document.discovery == DiscoveryState::Pending
                && document.profiles.is_empty(),
            show_banner: document.discovery == DiscoveryState::Skipped
                && document.profiles.is_empty(),
        })
    }

    pub(crate) async fn detect_local_servers(
        &self,
    ) -> Result<Vec<DetectedLlmServerDto>, LlmProfileError> {
        Ok(detect(
            &presets(),
            std::env::consts::OS,
            &self.host_policy,
            self.transport.as_ref(),
        )
        .await)
    }

    pub(crate) fn choose_discovery(
        &self,
        choice: LlmDiscoveryChoiceDto,
    ) -> Result<(), LlmProfileError> {
        let mut document = self.lock()?;
        let mut next = document.clone();
        next.discovery = match choice {
            LlmDiscoveryChoiceDto::Later => DiscoveryState::Skipped,
            LlmDiscoveryChoiceDto::Complete => DiscoveryState::Complete,
            LlmDiscoveryChoiceDto::Reset => DiscoveryState::Pending,
            LlmDiscoveryChoiceDto::Use { preset, model } => {
                self.assign_discovered_server(&mut next, preset, model)?;
                DiscoveryState::Complete
            }
        };
        self.persist(&next)?;
        *document = next;
        Ok(())
    }

    fn assign_discovered_server(
        &self,
        document: &mut LlmProfilesDocument,
        kind: LlmPresetDto,
        model: String,
    ) -> Result<(), LlmProfileError> {
        let preset = presets()
            .into_iter()
            .find(|preset| preset.kind == preset_from_dto(kind))
            .ok_or(LlmProfileError::InvalidConfiguration)?;
        if probe_url(&preset, std::env::consts::OS, &self.host_policy).is_none() {
            return Err(LlmProfileError::PolicyDenied);
        }
        if model.len() > 512 {
            return Err(LlmProfileError::InvalidConfiguration);
        }
        let mut draft = preset_draft(preset.kind, preset.name, preset.base_url);
        draft.model = model;
        let profile = profile_from_draft(Uuid::new_v4(), draft, None);
        validate_profile(&profile)?;
        let profile_id = match document.profiles.iter().find(|saved| {
            saved.preset == profile.preset
                && saved.base_url == profile.base_url
                && saved.model == profile.model
                && saved.credential_ref.is_none()
                && saved
                    .capabilities
                    .contains(&LlmApiCapability::ChatCompletions)
        }) {
            Some(saved) => saved.id,
            None => {
                let id = profile.id;
                document.profiles.push(profile.clone());
                id
            }
        };
        document.active_profile_id.get_or_insert(profile_id);
        let assignment = RoleAssignment {
            profile_id,
            model: profile.model,
            allow_cloud: false,
            thinking: document
                .roles
                .embeddings
                .as_ref()
                .map_or_else(ThinkingEffort::default, |role| role.thinking),
        };
        document.roles.chat = Some(RoleAssignment {
            thinking: document
                .roles
                .chat
                .as_ref()
                .map_or_else(ThinkingEffort::default, |role| role.thinking),
            ..assignment.clone()
        });
        document.roles.embeddings = Some(assignment);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_credentials::InMemoryCredentialStore;
    use sendril_llm::ReqwestLlmProbeTransport;
    use std::net::Ipv4Addr;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    /// A transport that answers the probe URLs it was given and refuses everything else.
    struct Answers(Vec<(String, Vec<u8>)>);

    #[async_trait::async_trait]
    impl LlmProbeTransport for Answers {
        async fn probe_local(
            &self,
            url: &str,
            timeout: Duration,
            _cancellation: &CancellationToken,
        ) -> Option<Vec<u8>> {
            assert_eq!(timeout, PROBE_TIMEOUT);
            self.0
                .iter()
                .find(|(known, _)| known == url)
                .map(|(_, body)| body.clone())
        }

        async fn discover_models(
            &self,
            _: &sendril_llm::LlmProbeRequest,
            _: &CancellationToken,
        ) -> Result<Option<Vec<String>>, sendril_llm::LlmError> {
            Err(sendril_llm::LlmError::Transport)
        }

        async fn stream_chat(
            &self,
            _: &sendril_llm::LlmProbeRequest,
            _: &CancellationToken,
        ) -> Result<sendril_llm::LlmProbeResponse, sendril_llm::LlmError> {
            Err(sendril_llm::LlmError::Transport)
        }

        async fn generate_chat(
            &self,
            _: &sendril_llm::LlmProbeRequest,
            _: &sendril_llm::LlmChatGeneration,
            _: &CancellationToken,
        ) -> Result<String, sendril_llm::LlmError> {
            Err(sendril_llm::LlmError::Transport)
        }
    }

    fn fixture<'a>(name: &'a str, base_url: &'a str) -> LocalServer<'a> {
        LocalServer {
            kind: LlmPreset::Vllm,
            name,
            base_url,
            path: "/models",
            os: None,
            list_field: "data",
            model_field: "id",
        }
    }

    #[tokio::test]
    async fn detection_goes_through_the_transport_and_keeps_only_servers_that_answer() {
        let (up, down, garbled) = (
            fixture("Up", "http://127.0.0.1:1"),
            fixture("Down", "http://127.0.0.1:2"),
            fixture("Garbled", "http://127.0.0.1:3"),
        );
        let policy = LlmHostPolicy::desktop();
        let url =
            |preset: &LocalServer<'_>| probe_url(preset, "test-os", &policy).unwrap().to_string();
        let transport = Answers(vec![
            (url(&up), br#"{"data":[{"id":"m1"},{"id":"m2"}]}"#.to_vec()),
            (url(&garbled), b"not json".to_vec()),
        ]);
        let found = detect(&[up, down, garbled], "test-os", &policy, &transport).await;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Up");
        assert_eq!(found[0].models, ["m1", "m2"]);
    }

    #[tokio::test]
    async fn a_transport_that_cannot_probe_finds_nothing() {
        let found = detect(
            &[fixture("Up", "http://127.0.0.1:1")],
            "test-os",
            &LlmHostPolicy::desktop(),
            &Answers(Vec::new()),
        )
        .await;
        assert!(found.is_empty());
    }

    #[test]
    fn built_in_presets_are_unique_and_only_numeric_loopback_is_eligible() {
        let policy = LlmHostPolicy::desktop();
        let mut kinds = BTreeSet::new();
        for preset in &presets() {
            assert!(kinds.insert(preset.kind));
            assert!(probe_url(preset, "macos", &policy).is_some());
            assert_eq!(
                probe_url(preset, "linux", &policy).is_some(),
                preset.kind != LlmPreset::Omlx
            );
            assert!(probe_url(preset, "macos", &LlmHostPolicy::server([])).is_none());
        }
        for base_url in [
            "https://example.com",
            "http://192.168.1.1",
            "http://localhost",
        ] {
            let preset = LocalServer {
                base_url,
                ..presets()[0]
            };
            assert!(probe_url(&preset, "macos", &policy).is_none());
        }
    }

    #[tokio::test]
    async fn detects_a_fixture_preset_by_its_declared_path_and_model_fields() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let fixture = LocalServer {
            kind: LlmPreset::Vllm,
            name: "Fixture AI",
            base_url: &base_url,
            path: "/fixture/models",
            os: None,
            list_field: "catalogue",
            model_field: "key",
        };
        let upstream = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            assert_eq!(line, "GET /fixture/models HTTP/1.1\r\n");
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            let body =
                r#"{"catalogue":[{"key":"fixture-model"},{"key":"fixture-model"},{"key":""}]}"#;
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        });
        let found = detect(
            &[fixture],
            "fixture-os",
            &LlmHostPolicy::desktop(),
            &ReqwestLlmProbeTransport::new(),
        )
        .await;
        upstream.await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Fixture AI");
        assert_eq!(found[0].base_url, base_url);
        assert_eq!(found[0].preset, LlmPresetDto::Vllm);
        assert_eq!(found[0].models, ["fixture-model"]);
        assert!(result(&fixture, b"{}").is_none());
        assert!(
            result(&fixture, br#"{"catalogue":[]}"#)
                .unwrap()
                .models
                .is_empty()
        );
    }

    #[test]
    fn first_run_state_persists_and_local_setup_binds_both_roles_atomically() {
        let directory = tempfile::tempdir().unwrap();
        let open = || {
            LlmProfileService::new(
                SettingsStore::new(directory.path()),
                Arc::new(InMemoryCredentialStore::new()),
                Arc::new(ReqwestLlmProbeTransport::new()),
                LlmHostPolicy::desktop(),
            )
            .unwrap()
        };
        let service = open();
        assert!(service.discovery_status().unwrap().first_run_pending);
        service
            .choose_discovery(LlmDiscoveryChoiceDto::Later)
            .unwrap();
        let service = open();
        let skipped = service.discovery_status().unwrap();
        assert!(!skipped.first_run_pending);
        assert!(skipped.show_banner);
        service
            .choose_discovery(LlmDiscoveryChoiceDto::Complete)
            .unwrap();
        assert!(!open().discovery_status().unwrap().show_banner);
        service
            .choose_discovery(LlmDiscoveryChoiceDto::Reset)
            .unwrap();
        assert!(open().discovery_status().unwrap().first_run_pending);

        assert_eq!(
            service.choose_discovery(LlmDiscoveryChoiceDto::Use {
                preset: LlmPresetDto::OpenAiCompatible,
                model: "cloud".into(),
            }),
            Err(LlmProfileError::InvalidConfiguration)
        );
        assert!(open().discovery_status().unwrap().first_run_pending);
        let choose = LlmDiscoveryChoiceDto::Use {
            preset: LlmPresetDto::Ollama,
            model: "local-model".into(),
        };
        service.choose_discovery(choose.clone()).unwrap();
        service.choose_discovery(choose).unwrap();
        let service = open();
        assert!(!service.discovery_status().unwrap().first_run_pending);
        let profiles = service.list().unwrap();
        assert_eq!(profiles.len(), 1);
        let roles = service.roles().unwrap();
        for role in [roles.chat.unwrap(), roles.embeddings.unwrap()] {
            assert_eq!(role.profile_id, profiles[0].id);
            assert_eq!(role.model, "local-model");
            assert!(!role.allow_cloud);
        }
    }
}
