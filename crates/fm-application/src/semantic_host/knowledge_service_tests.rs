//! Facade-level knowledge-service tests: they drive `FileManagerService`, so they stay with the
//! host composition (task 0378).

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use fm_semantic_conversion::{ChunkProvenance, Provenance};
    use fm_semantic_worker::knowledge_retrieval::{
        KnowledgeCapabilities as WorkerKnowledgeCapabilities, KnowledgeEvidence,
        KnowledgeRetrieval, KnowledgeRetrievalRequest, KnowledgeRoute, RankContribution,
        RetrievalTrace, RouteFallbackReason, RouteOutcome, TracedEvidence,
    };
    use fm_transport_dto::{
        CancelKnowledgeSearchRequestDto, ExecuteKnowledgeSearchRequestDto,
        GenerateKnowledgeAnswerRequestDto, KnowledgeNeedDto, KnowledgeQueryDraftDto,
        KnowledgeRetrievalModeDto, KnowledgeScopeDto, KnowledgeScopeKindDto,
        ListKnowledgeRootsRequestDto, ParseKnowledgeQueryRequestDto, PlanKnowledgeSearchRequestDto,
        ResolveKnowledgeSourceRequestDto, RuntimeKindDto,
    };
    use tokio_util::sync::CancellationToken;
    use uuid::Uuid;

    use crate::error::ApplicationError;
    use crate::knowledge_release::KnowledgeReleaseAccess;
    use crate::knowledge_search::KnowledgeRetrievalCapability;
    use crate::semantic_library::{
        SemanticAccessContext, SemanticFolderContext, SemanticIndexingObservation,
        SemanticLibraryService,
    };
    use crate::service::FileManagerService;

    pub(super) struct RecordingCapability {
        evidence: Mutex<Vec<KnowledgeEvidence>>,
        requests: Mutex<Vec<KnowledgeRetrievalRequest>>,
    }

    impl RecordingCapability {
        pub(super) fn new(evidence: Vec<KnowledgeEvidence>) -> Self {
            Self {
                evidence: Mutex::new(evidence),
                requests: Mutex::new(Vec::new()),
            }
        }

        /// Replaces the returned evidence once the fixture knows the exact
        /// authorized occurrence identity the host catalog assigned.
        /// Returns every request the coordinator issued to the worker.
        pub(super) fn requests(&self) -> Vec<KnowledgeRetrievalRequest> {
            self.requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        }

        pub(super) fn set_evidence(&self, evidence: Vec<KnowledgeEvidence>) {
            *self
                .evidence
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = evidence;
        }

        fn evidence(&self) -> Vec<KnowledgeEvidence> {
            self.evidence
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        }
    }

    #[async_trait]
    impl KnowledgeRetrievalCapability for RecordingCapability {
        async fn capabilities(&self) -> WorkerKnowledgeCapabilities {
            WorkerKnowledgeCapabilities {
                full_text: true,
                query_embeddings: false,
            }
        }

        async fn retrieve(
            &self,
            request: KnowledgeRetrievalRequest,
            cancellation: &CancellationToken,
        ) -> Result<KnowledgeRetrieval, crate::knowledge_search::KnowledgeSearchError> {
            if cancellation.is_cancelled() {
                return Err(crate::knowledge_search::KnowledgeSearchError::Cancelled);
            }
            let coverage = request.coverage;
            self.requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(request);
            let evidence = self.evidence();
            let route = RouteOutcome {
                requested: KnowledgeRoute::Hybrid,
                applied: KnowledgeRoute::FullText,
                fallback_reason: Some(RouteFallbackReason::QueryEmbeddingsUnavailable),
            };
            let capabilities = WorkerKnowledgeCapabilities {
                full_text: true,
                query_embeddings: false,
            };
            Ok(KnowledgeRetrieval {
                route,
                capabilities,
                token_count: evidence.iter().map(|row| row.token_count).sum(),
                coverage,
                trace: Some(RetrievalTrace {
                    route,
                    capabilities,
                    rank_constant: 60,
                    queries: Vec::new(),
                    entries: evidence
                        .iter()
                        .map(|row| TracedEvidence {
                            record_id: row.record_id.clone(),
                            occurrence_id: row.occurrence_id.clone(),
                            source_id: row.source_id.clone(),
                            document_id: row.document_id.clone(),
                            contributions: vec![RankContribution {
                                query_index: 1,
                                route: KnowledgeRoute::FullText,
                                rank: 1,
                            }],
                            fused_score: 0.016,
                            final_rank: row.final_rank,
                            provenance: row.provenance.clone(),
                            adjacent: row.adjacent,
                            generated: row.generated,
                            unavailable: row.unavailable,
                            stale: row.stale,
                        })
                        .collect(),
                }),
                evidence,
            })
        }
    }

    pub(super) fn evidence(record_id: &str, source_id: &str) -> KnowledgeEvidence {
        KnowledgeEvidence {
            record_id: record_id.to_owned(),
            occurrence_id: format!("{source_id}#0"),
            source_id: source_id.to_owned(),
            duplicate_source_ids: Vec::new(),
            document_id: format!("{source_id}-doc"),
            library_id: "library".to_owned(),
            chunk_kind: "chunk".to_owned(),
            excerpt: "Rotor blades".to_owned(),
            content: "Rotor blades convert wind into torque.".to_owned(),
            token_count: 9,
            section_path: vec!["Design".to_owned()],
            provenance: ChunkProvenance::Exact(Provenance::TextLines {
                start_line: 1,
                end_line: 4,
            }),
            media_type: Some("text/plain".to_owned()),
            modified_at_ms: Some(10),
            indexed_content_hash: "sha256:rotor".to_owned(),
            generation: 1,
            pdf_image_skipped_pages: None,
            source_position: 0,
            generated: false,
            unavailable: false,
            stale: false,
            adjacent: false,
            final_rank: 1,
        }
    }

    pub(super) struct Fixture {
        _directory: tempfile::TempDir,
        pub(super) service: FileManagerService,
        pub(super) workspace_id: Uuid,
        pub(super) source_id: String,
        pub(super) root_id: String,
    }

    pub(super) fn fixture(capability: Arc<dyn KnowledgeRetrievalCapability>) -> Fixture {
        let directory = tempfile::tempdir().expect("temporary directory");
        let library = SemanticLibraryService::deterministic_mock();
        let workspace_id = fm_domain::WorkspaceId::new();
        let folder = SemanticFolderContext::new(
            workspace_id,
            fm_domain::Location::parse("file:///indexed-library").expect("location"),
        );
        let preview = library
            .preview_enrolment(&SemanticAccessContext::Host, folder.clone(), true)
            .expect("preview enrolment");
        library
            .confirm_enrolment(
                &SemanticAccessContext::Host,
                &preview.confirmation_id,
                preview.policy_revision,
                &folder,
            )
            .expect("confirm enrolment");
        let root_id = library
            .status(&SemanticAccessContext::Host)
            .expect("status")
            .roots[0]
            .id
            .clone();
        let source_id = library
            .record_indexing_observation(
                &SemanticAccessContext::Host,
                SemanticIndexingObservation {
                    entry_id: fm_domain::EntryId::new(),
                    location: fm_domain::Location::parse("file:///indexed-library/turbines.md")
                        .expect("location"),
                    content_fingerprint: fm_semantic_library::ContentFingerprint::new(
                        "sha256:turbines",
                    )
                    .expect("fingerprint"),
                    root_id: root_id.parse().expect("root id"),
                    workspace_ids: vec![workspace_id],
                    source_bytes: 512,
                    streamed_source: false,
                },
            )
            .expect("record observation")
            .to_string();
        let service = FileManagerService::new(
            RuntimeKindDto::Tauri,
            directory.path(),
            directory.path().join("settings"),
        )
        .with_semantic_library_service(library)
        .with_knowledge_retrieval_capability(capability);
        Fixture {
            _directory: directory,
            service,
            workspace_id: workspace_id.into(),
            source_id,
            root_id,
        }
    }

    fn draft() -> KnowledgeQueryDraftDto {
        KnowledgeQueryDraftDto {
            about: vec!["wind turbines".to_owned()],
            needs: vec![KnowledgeNeedDto::Definition],
            ..KnowledgeQueryDraftDto::default()
        }
    }

    fn scope(workspace_id: Uuid) -> KnowledgeScopeDto {
        KnowledgeScopeDto {
            kind: KnowledgeScopeKindDto::EntireLibrary,
            workspace_id,
            enrolled_root_ids: Vec::new(),
            folder: None,
            semantic_source_ids: Vec::new(),
        }
    }

    #[tokio::test]
    async fn knowledge_search_completes_full_text_only_with_no_llm_profile_configured() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);

        let capabilities = fixture.service.knowledge_capabilities().await;
        assert!(!capabilities.answer_generation);

        let result = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::Hybrid,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("search must succeed without any generation profile");

        assert!(!result.capabilities.answer_generation);
        assert!(result.capabilities.full_text);
        assert_eq!(
            result.route.applied,
            fm_transport_dto::KnowledgeRouteDto::FullText
        );
        assert!(result.route.fallback_reason.is_some());
        assert_eq!(result.evidence.len(), 1);
        assert_eq!(result.evidence[0].source_id, fixture.source_id);
        assert_eq!(result.evidence[0].final_rank, 1);
        assert!(!result.evidence[0].reasons.is_empty());
        assert!(!result.evidence[0].provenance.is_empty());
        assert_eq!(result.withheld_unauthorized, 0);
        assert!(result.evidence_fingerprint.starts_with("sha256:"));
        assert_eq!(result.coverage.eligible, 1);
        assert!(result.plan.searches.len() >= 2);
    }

    #[tokio::test]
    async fn knowledge_search_preserves_the_selected_dense_query_intent() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);
        for (selected, expected) in [
            (
                fm_transport_dto::KnowledgeQueryIntentDto::Search,
                fm_semantic_protocol::v1::QueryIntent::Search,
            ),
            (
                fm_transport_dto::KnowledgeQueryIntentDto::QuestionAnswering,
                fm_semantic_protocol::v1::QueryIntent::QuestionAnswering,
            ),
            (
                fm_transport_dto::KnowledgeQueryIntentDto::CodeRetrieval,
                fm_semantic_protocol::v1::QueryIntent::CodeRetrieval,
            ),
        ] {
            fixture
                .service
                .execute_knowledge_search(
                    &SemanticAccessContext::Host,
                    ExecuteKnowledgeSearchRequestDto {
                        request_id: Uuid::new_v4(),
                        draft: draft(),
                        scope: scope(fixture.workspace_id),
                        mode: KnowledgeRetrievalModeDto::Hybrid,
                        intent: selected,
                        options: None,
                    },
                )
                .await
                .expect("selected search");
            assert_eq!(capability.requests().last().unwrap().intent, expected);
        }
    }

    #[tokio::test]
    async fn entire_library_knowledge_search_cannot_cross_workspaces() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);
        let replacement_workspace = Uuid::new_v4();

        let error = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(replacement_workspace),
                    mode: KnowledgeRetrievalModeDto::Hybrid,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect_err("another workspace's root must not be searched");

        assert!(matches!(error, ApplicationError::NotFound));
        assert!(capability.requests().is_empty());
    }

    /// A build without a measured go decision must fail closed everywhere the
    /// backend can be reached, not only in the UI that hides the surface.
    #[tokio::test]
    async fn an_unqualified_release_build_reports_and_serves_nothing() {
        let capability = Arc::new(RecordingCapability::new(vec![evidence("r1", "source")]));
        let mut fixture = fixture(capability.clone());
        fixture.service = fixture
            .service
            .with_knowledge_release_access(KnowledgeReleaseAccess::Unqualified);

        let capabilities = fixture.service.knowledge_capabilities().await;
        assert!(!capabilities.full_text);
        assert!(!capabilities.semantic);
        assert!(!capabilities.answer_generation);

        let plan_error = fixture
            .service
            .plan_knowledge_search(
                &SemanticAccessContext::Host,
                PlanKnowledgeSearchRequestDto {
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::Hybrid,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect_err("planning must not run in an unqualified build");
        assert!(matches!(plan_error, ApplicationError::ProviderUnavailable));

        let search_error = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::Hybrid,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect_err("search must not run in an unqualified build");
        assert!(matches!(
            search_error,
            ApplicationError::ProviderUnavailable
        ));

        let answer_error = fixture
            .service
            .generate_knowledge_answer(
                &SemanticAccessContext::Host,
                GenerateKnowledgeAnswerRequestDto {
                    request_id: Uuid::new_v4(),
                    workspace_id: fixture.workspace_id,
                    evidence_fingerprint: "sha256:absent".to_owned(),
                    question: None,
                    profile_id: Uuid::new_v4(),
                    allow_model_knowledge: false,
                    action: None,
                    context: None,
                    constraints: Vec::new(),
                    depth: None,
                    output: None,
                },
            )
            .await
            .expect_err("answers must not run in an unqualified build");
        assert!(matches!(
            answer_error,
            ApplicationError::ProviderUnavailable
        ));

        assert!(
            capability
                .requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty(),
            "no request may reach the worker in an unqualified build"
        );
    }

    /// Developer, test, and qualified builds keep the complete surface.
    #[tokio::test]
    async fn a_qualified_build_keeps_planning_and_searching() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let mut fixture = fixture(capability.clone());
        fixture.service = fixture
            .service
            .with_knowledge_release_access(KnowledgeReleaseAccess::Qualified);
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);

        let capabilities = fixture.service.knowledge_capabilities().await;
        assert!(capabilities.full_text);

        fixture
            .service
            .plan_knowledge_search(
                &SemanticAccessContext::Host,
                PlanKnowledgeSearchRequestDto {
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::Hybrid,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("planning must run in a qualified build");
        let result = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::Hybrid,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("search must run in a qualified build");
        assert_eq!(result.evidence.len(), 1);
    }

    #[tokio::test]
    async fn evidence_outside_current_authorization_is_withheld_from_the_result() {
        let fixture = fixture(Arc::new(RecordingCapability::new(vec![evidence(
            "r1",
            "unauthorized-source",
        )])));

        let result = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("search runs and reports honest authorization");

        assert!(result.evidence.is_empty());
        assert_eq!(result.withheld_unauthorized, 1);
    }

    #[tokio::test]
    async fn a_scope_naming_an_unauthorized_root_is_denied_before_retrieval() {
        let capability = Arc::new(RecordingCapability::new(vec![evidence("r1", "source")]));
        let fixture = fixture(capability.clone());

        let error = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: KnowledgeScopeDto {
                        kind: KnowledgeScopeKindDto::EnrolledRoots,
                        workspace_id: Uuid::new_v4(),
                        enrolled_root_ids: vec![fixture.root_id.clone()],
                        folder: None,
                        semantic_source_ids: Vec::new(),
                    },
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect_err("a root outside the workspace must be denied");

        assert!(matches!(
            error,
            ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_)
        ));
        assert!(
            capability
                .requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty()
        );
    }

    #[tokio::test]
    async fn cancelling_a_search_before_it_starts_stops_it() {
        let capability = Arc::new(RecordingCapability::new(vec![evidence("r1", "source")]));
        let fixture = fixture(capability.clone());
        let request_id = Uuid::new_v4();

        assert!(
            !fixture
                .service
                .cancel_knowledge_search(CancelKnowledgeSearchRequestDto { request_id })
        );
        let error = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id,
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect_err("a cancelled search must not return evidence");

        assert!(matches!(error, ApplicationError::OperationCancelled));
    }

    #[tokio::test]
    async fn planning_previews_searches_and_the_answer_fields_retrieval_never_reads() {
        let fixture = fixture(Arc::new(RecordingCapability::new(Vec::new())));

        let plan = fixture
            .service
            .plan_knowledge_search(
                &SemanticAccessContext::Host,
                PlanKnowledgeSearchRequestDto {
                    draft: KnowledgeQueryDraftDto {
                        about: vec!["wind turbines".to_owned()],
                        needs: vec![KnowledgeNeedDto::Procedure],
                        context: Some("a maintenance report".to_owned()),
                        constraints: vec!["cite sources".to_owned()],
                        ..KnowledgeQueryDraftDto::default()
                    },
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::Hybrid,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("plan must succeed");

        assert_eq!(plan.subjects, vec!["wind turbines".to_owned()]);
        assert!(
            plan.searches
                .iter()
                .all(|search| !search.text.contains("maintenance report"))
        );
        assert!(
            plan.excluded_from_retrieval
                .iter()
                .any(|field| field.field == "to")
        );
        assert!(
            plan.excluded_from_retrieval
                .iter()
                .any(|field| field.field == "constraint")
        );
        assert_eq!(plan.authorized_sources, 1);
        assert_eq!(plan.scope_label, "All indexed folders in workspace");
    }

    #[tokio::test]
    async fn a_per_window_fork_sees_the_roots_enrolled_by_its_named_workspace() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let service = FileManagerService::new(
            RuntimeKindDto::Tauri,
            directory.path(),
            directory.path().join("settings"),
        )
        .with_semantic_library_service(SemanticLibraryService::deterministic_mock())
        .with_knowledge_retrieval_capability(Arc::new(RecordingCapability::new(Vec::new())));
        let named = service
            .create_workspace(Some("Library".to_owned()))
            .await
            .expect("named workspace");
        let library = service.semantic_library().await;
        let folder = SemanticFolderContext::new(
            named.id.into(),
            fm_domain::Location::parse("file:///indexed-library").expect("location"),
        );
        let preview = library
            .preview_enrolment(&SemanticAccessContext::Host, folder.clone(), true)
            .expect("preview enrolment");
        library
            .confirm_enrolment(
                &SemanticAccessContext::Host,
                &preview.confirmation_id,
                preview.policy_revision,
                &folder,
            )
            .expect("confirm enrolment");

        let fork = service
            .fork_workspace(Some(named.id))
            .await
            .expect("fork workspace");
        assert_ne!(fork.id, named.id);

        let roots = service
            .list_knowledge_roots(
                &SemanticAccessContext::Host,
                ListKnowledgeRootsRequestDto {
                    workspace_id: fork.id,
                },
            )
            .await
            .expect("roots");
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].label, "indexed-library");
    }

    #[tokio::test]
    async fn roots_parsing_and_source_navigation_stay_available_without_an_llm() {
        let fixture = fixture(Arc::new(RecordingCapability::new(Vec::new())));

        let roots = fixture
            .service
            .list_knowledge_roots(
                &SemanticAccessContext::Host,
                ListKnowledgeRootsRequestDto {
                    workspace_id: fixture.workspace_id,
                },
            )
            .await
            .expect("roots");
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].root_id, fixture.root_id);
        assert_eq!(roots[0].label, "indexed-library");
        assert_eq!(roots[0].indexed_generation, 0);
        assert_eq!(roots[0].indexed_sources, 1);
        assert_eq!(roots[0].confirmed_completed_sources, 0);
        assert_eq!(roots[0].unverified_legacy_sources, 0);

        let interpretation = fixture
            .service
            .parse_knowledge_query(ParseKnowledgeQueryRequestDto {
                text: "about: wind turbines\nneed: procedure\ndo: apply\nto: a maintenance report"
                    .to_owned(),
            });
        assert_eq!(interpretation.draft.about, vec!["wind turbines".to_owned()]);
        assert_eq!(
            interpretation.draft.needs,
            vec![KnowledgeNeedDto::Procedure]
        );
        assert!(
            interpretation
                .excluded_from_retrieval
                .iter()
                .any(|field| field.field == "do")
        );
        assert!(
            interpretation
                .dsl_multiline
                .contains("about: wind turbines")
        );

        let resolved = fixture
            .service
            .resolve_knowledge_source(
                &SemanticAccessContext::Host,
                ResolveKnowledgeSourceRequestDto {
                    workspace_id: fixture.workspace_id,
                    source_id: fixture.source_id.clone(),
                },
            )
            .await
            .expect("evidence sources resolve to an exact location");
        assert_eq!(resolved.location.uri, "file:///indexed-library/turbines.md");
    }

    fn answer_request(
        workspace_id: Uuid,
        evidence_fingerprint: &str,
    ) -> GenerateKnowledgeAnswerRequestDto {
        GenerateKnowledgeAnswerRequestDto {
            request_id: Uuid::new_v4(),
            workspace_id,
            evidence_fingerprint: evidence_fingerprint.to_owned(),
            question: None,
            profile_id: Uuid::new_v4(),
            allow_model_knowledge: false,
            action: Some(fm_transport_dto::KnowledgeActionDto::Explain),
            context: Some("a maintenance report".to_owned()),
            constraints: vec!["cite sources".to_owned()],
            depth: Some(fm_transport_dto::KnowledgeAnswerDepthDto::Brief),
            output: Some(fm_transport_dto::KnowledgeOutputFormatDto::Bullets),
        }
    }

    /// Search must remain complete and answering must be refused — never
    /// silently attempted — when nothing is configured to generate with.
    #[tokio::test]
    async fn answering_without_a_generation_profile_is_refused_and_search_stays_complete() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);
        let result = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("search succeeds without generation");
        assert!(!result.capabilities.answer_generation);

        let error = fixture
            .service
            .generate_knowledge_answer(
                &SemanticAccessContext::Host,
                answer_request(fixture.workspace_id, &result.evidence_fingerprint),
            )
            .await
            .expect_err("no profile means no answer");

        assert!(matches!(error, ApplicationError::ProviderUnavailable));
        assert_eq!(
            capability.requests().len(),
            1,
            "answering must not retrieve"
        );
    }

    /// The cache is the only bridge between search and answer. A fingerprint
    /// that was never produced — or was evicted — must demand an explicit new
    /// search instead of triggering one.
    #[tokio::test]
    async fn an_unknown_evidence_fingerprint_requires_an_explicit_refresh() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);
        fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("search");

        let error = fixture
            .service
            .generate_knowledge_answer(
                &SemanticAccessContext::Host,
                answer_request(fixture.workspace_id, "sha256:never-produced"),
            )
            .await
            .expect_err("an unknown evidence set is not answerable");

        match error {
            ApplicationError::KnowledgeEvidenceRefreshRequired {
                evidence_fingerprint,
            } => assert_eq!(evidence_fingerprint, "sha256:never-produced"),
            other => panic!("expected a typed refresh-required failure, got {other:?}"),
        }
        assert_eq!(
            capability.requests().len(),
            1,
            "a cache miss must never rerun retrieval"
        );
    }

    /// A retained evidence set belongs to the workspace that produced it. A
    /// different workspace must observe a plain refresh-required miss rather
    /// than any evidence, and must not cause a retrieval either.
    #[tokio::test]
    async fn a_retained_evidence_set_is_not_answerable_from_another_workspace() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);
        let result = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("search");

        let error = fixture
            .service
            .generate_knowledge_answer(
                &SemanticAccessContext::Host,
                answer_request(Uuid::new_v4(), &result.evidence_fingerprint),
            )
            .await
            .expect_err("another workspace must not answer from this evidence");

        assert!(
            matches!(
                error,
                ApplicationError::KnowledgeEvidenceRefreshRequired { .. }
                    | ApplicationError::NotFound
                    | ApplicationError::PermissionDenied
                    | ApplicationError::ProviderUnavailable
            ),
            "unexpected failure: {error:?}"
        );
        assert_eq!(capability.requests().len(), 1);
    }

    /// Knowledge answers must not introduce persistent conversation storage,
    /// and must leave the existing saved-Ask evidence lifecycle untouched:
    /// nothing is created by searching, and deleting an unknown conversation
    /// still reports that it does not exist.
    #[tokio::test]
    async fn knowledge_search_and_answers_add_no_saved_conversation_storage() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);
        let result = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: scope(fixture.workspace_id),
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("search");

        let _ = fixture
            .service
            .generate_knowledge_answer(
                &SemanticAccessContext::Host,
                answer_request(fixture.workspace_id, &result.evidence_fingerprint),
            )
            .await;

        let saved = fixture
            .service
            .list_saved_rag_conversations(&SemanticAccessContext::Host, fixture.workspace_id)
            .expect("saved Ask conversations remain listable");
        assert!(
            saved.is_empty(),
            "knowledge search and answers must not persist conversations"
        );
        let error = fixture
            .service
            .delete_rag_conversation(
                &SemanticAccessContext::Host,
                fm_transport_dto::DeleteRagConversationRequestDto {
                    conversation_id: Uuid::new_v4(),
                },
            )
            .expect_err("deleting an unknown conversation still reports not found");
        assert!(matches!(error, ApplicationError::NotFound));
    }

    /// Cancellation must be available before generation starts, exactly like
    /// search cancellation, on both hosts.
    #[tokio::test]
    async fn cancelling_an_answer_before_it_starts_is_accepted() {
        let fixture = fixture(Arc::new(RecordingCapability::new(Vec::new())));
        let request_id = Uuid::new_v4();

        assert!(!fixture.service.cancel_knowledge_answer(
            fm_transport_dto::CancelKnowledgeAnswerRequestDto { request_id }
        ));
    }
}

#[cfg(test)]
mod resolved_scope_tests {
    use std::sync::Arc;

    use fm_transport_dto::{
        ExecuteKnowledgeSearchRequestDto, KnowledgeNeedDto, KnowledgeQueryDraftDto,
        KnowledgeRetrievalModeDto, KnowledgeScopeDto, KnowledgeScopeKindDto,
        KnowledgeScopeSelectorDto, KnowledgeScopeSelectorKindDto, PlanKnowledgeSearchRequestDto,
    };
    use uuid::Uuid;

    use super::tests::{RecordingCapability, evidence, fixture};
    use crate::semantic_library::SemanticAccessContext;

    fn draft() -> KnowledgeQueryDraftDto {
        KnowledgeQueryDraftDto {
            about: vec!["wind turbines".to_owned()],
            needs: vec![KnowledgeNeedDto::Definition],
            ..KnowledgeQueryDraftDto::default()
        }
    }

    /// The plan must describe the scope that was actually resolved, including
    /// roots that only a DSL `scope:` selector named, not the broad request.
    #[tokio::test]
    async fn the_plan_describes_the_resolved_scope_including_dsl_root_selectors() {
        let fixture = fixture(Arc::new(RecordingCapability::new(Vec::new())));

        let plan = fixture
            .service
            .plan_knowledge_search(
                &SemanticAccessContext::Host,
                PlanKnowledgeSearchRequestDto {
                    draft: KnowledgeQueryDraftDto {
                        scopes: vec![KnowledgeScopeSelectorDto {
                            kind: KnowledgeScopeSelectorKindDto::Root,
                            id: Some(fixture.root_id.clone()),
                        }],
                        ..draft()
                    },
                    scope: KnowledgeScopeDto {
                        kind: KnowledgeScopeKindDto::EntireLibrary,
                        workspace_id: fixture.workspace_id,
                        enrolled_root_ids: Vec::new(),
                        folder: None,
                        semantic_source_ids: Vec::new(),
                    },
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("plan");

        assert_eq!(plan.scope.kind, KnowledgeScopeKindDto::EnrolledRoots);
        assert_eq!(plan.scope.enrolled_root_ids, vec![fixture.root_id.clone()]);
        assert_eq!(plan.scope_label, "1 indexed root(s)");
        assert!(plan.scope_is_exact);
        assert_eq!(plan.authorized_sources, 1);
    }

    /// A `root:` selector without an identity names nothing. Widening it to the
    /// whole library would search every enrolled root the caller has, so it is
    /// rejected instead.
    #[tokio::test]
    async fn a_root_selector_without_an_id_is_rejected_rather_than_widened() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());

        let error = fixture
            .service
            .plan_knowledge_search(
                &SemanticAccessContext::Host,
                PlanKnowledgeSearchRequestDto {
                    draft: KnowledgeQueryDraftDto {
                        scopes: vec![KnowledgeScopeSelectorDto {
                            kind: KnowledgeScopeSelectorKindDto::Root,
                            id: None,
                        }],
                        ..draft()
                    },
                    scope: KnowledgeScopeDto {
                        kind: KnowledgeScopeKindDto::EntireLibrary,
                        workspace_id: fixture.workspace_id,
                        enrolled_root_ids: Vec::new(),
                        folder: None,
                        semantic_source_ids: Vec::new(),
                    },
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect_err("an identity-less root selector must be rejected");

        assert!(matches!(
            error,
            crate::error::ApplicationError::InvalidRequest(_)
                | crate::error::ApplicationError::Rejected(_)
        ));
        assert!(capability.requests().is_empty());
    }

    /// The same rule holds for `workspace:`, and it holds on the execution
    /// path, not only while planning.
    #[tokio::test]
    async fn a_workspace_selector_without_an_id_is_rejected_before_retrieval() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());

        let error = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: KnowledgeQueryDraftDto {
                        scopes: vec![KnowledgeScopeSelectorDto {
                            kind: KnowledgeScopeSelectorKindDto::Workspace,
                            id: None,
                        }],
                        ..draft()
                    },
                    scope: KnowledgeScopeDto {
                        kind: KnowledgeScopeKindDto::EntireLibrary,
                        workspace_id: fixture.workspace_id,
                        enrolled_root_ids: Vec::new(),
                        folder: None,
                        semantic_source_ids: Vec::new(),
                    },
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect_err("an identity-less workspace selector must be rejected");

        assert!(matches!(
            error,
            crate::error::ApplicationError::InvalidRequest(_)
                | crate::error::ApplicationError::Rejected(_)
        ));
        assert!(capability.requests().is_empty());
    }

    /// A search runs inside exactly one workspace's authorization, so a
    /// `workspace:` selector naming a different one cannot be honored and is
    /// refused rather than quietly ignored.
    #[tokio::test]
    async fn a_workspace_selector_for_another_workspace_is_refused() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());

        let error = fixture
            .service
            .plan_knowledge_search(
                &SemanticAccessContext::Host,
                PlanKnowledgeSearchRequestDto {
                    draft: KnowledgeQueryDraftDto {
                        scopes: vec![KnowledgeScopeSelectorDto {
                            kind: KnowledgeScopeSelectorKindDto::Workspace,
                            id: Some(Uuid::new_v4().to_string()),
                        }],
                        ..draft()
                    },
                    scope: KnowledgeScopeDto {
                        kind: KnowledgeScopeKindDto::EntireLibrary,
                        workspace_id: fixture.workspace_id,
                        enrolled_root_ids: Vec::new(),
                        folder: None,
                        semantic_source_ids: Vec::new(),
                    },
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect_err("a foreign workspace selector must be refused");

        assert!(matches!(
            error,
            crate::error::ApplicationError::InvalidRequest(_)
                | crate::error::ApplicationError::Rejected(_)
        ));
        assert!(capability.requests().is_empty());
    }

    /// A `workspace:` selector that names the requested workspace is honored,
    /// and the returned plan still describes exactly what was searched.
    #[tokio::test]
    async fn a_matching_workspace_selector_is_honored_and_reported_exactly() {
        let fixture = fixture(Arc::new(RecordingCapability::new(Vec::new())));

        let plan = fixture
            .service
            .plan_knowledge_search(
                &SemanticAccessContext::Host,
                PlanKnowledgeSearchRequestDto {
                    draft: KnowledgeQueryDraftDto {
                        scopes: vec![KnowledgeScopeSelectorDto {
                            kind: KnowledgeScopeSelectorKindDto::Workspace,
                            id: Some(fixture.workspace_id.to_string()),
                        }],
                        ..draft()
                    },
                    scope: KnowledgeScopeDto {
                        kind: KnowledgeScopeKindDto::EntireLibrary,
                        workspace_id: fixture.workspace_id,
                        enrolled_root_ids: Vec::new(),
                        folder: None,
                        semantic_source_ids: Vec::new(),
                    },
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("a selector naming the requested workspace is honored");

        assert_eq!(plan.scope.kind, KnowledgeScopeKindDto::EntireLibrary);
        assert!(plan.scope.enrolled_root_ids.is_empty());
        assert!(plan.scope_is_exact);
    }

    /// A folder scope is not expressible as an index filter, so its exact
    /// authorized sources travel with the request and the worker applies them
    /// before spending its result budget.
    #[tokio::test]
    async fn a_folder_scope_sends_its_exact_authorized_sources_to_the_worker() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);

        let result = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: KnowledgeScopeDto {
                        kind: KnowledgeScopeKindDto::CurrentFolder,
                        workspace_id: fixture.workspace_id,
                        enrolled_root_ids: Vec::new(),
                        folder: Some(
                            fm_domain::Location::parse("file:///indexed-library")
                                .expect("location")
                                .into(),
                        ),
                        semantic_source_ids: Vec::new(),
                    },
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("folder-scoped search");

        let issued = capability.requests();
        assert_eq!(issued.len(), 1);
        assert_eq!(issued[0].scopes.len(), 1);
        assert!(
            issued[0].scopes[0]
                .source_restriction
                .allowed_source_ids
                .contains(&fixture.source_id)
        );
        assert_eq!(result.plan.scope.kind, KnowledgeScopeKindDto::CurrentFolder);
        assert!(result.plan.scope_is_exact);
        assert!(result.coverage.scope_is_exact);
    }

    #[tokio::test]
    async fn enrolled_workspace_roots_find_the_same_source_from_either_folder() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        capability.set_evidence(vec![evidence("r1", &fixture.source_id)]);
        let request = || ExecuteKnowledgeSearchRequestDto {
            request_id: Uuid::new_v4(),
            draft: draft(),
            scope: KnowledgeScopeDto {
                kind: KnowledgeScopeKindDto::EnrolledRoots,
                workspace_id: fixture.workspace_id,
                enrolled_root_ids: vec![fixture.root_id.clone()],
                folder: None,
                semantic_source_ids: Vec::new(),
            },
            mode: KnowledgeRetrievalModeDto::FullText,
            intent: Default::default(),
            options: None,
        };
        for _viewed_folder in ["file:///indexed-library", "file:///indexed-library/other"] {
            let result = fixture
                .service
                .execute_knowledge_search(&SemanticAccessContext::Host, request())
                .await
                .expect("root-scoped search is independent of the displayed folder");
            assert_eq!(result.plan.scope.kind, KnowledgeScopeKindDto::EnrolledRoots);
            assert!(
                result
                    .evidence
                    .iter()
                    .any(|row| row.source_id == fixture.source_id)
            );
        }
        assert_eq!(capability.requests().len(), 2);
        assert!(capability.requests().iter().all(|issued| {
            issued.scopes[0].filters.root_id.as_deref() == Some(fixture.root_id.as_str())
                && issued.scopes[0].filters.tenant_id == fixture.workspace_id.to_string()
        }));

        let mut only_other_folder = request();
        only_other_folder.scope.kind = KnowledgeScopeKindDto::CurrentFolder;
        only_other_folder.scope.enrolled_root_ids.clear();
        only_other_folder.scope.folder = Some(
            fm_domain::Location::parse("file:///indexed-library/other")
                .unwrap()
                .into(),
        );
        assert!(matches!(
            fixture
                .service
                .execute_knowledge_search(&SemanticAccessContext::Host, only_other_folder)
                .await,
            Err(crate::error::ApplicationError::NotFound)
        ));
        assert_eq!(capability.requests().len(), 2);
    }

    /// Coverage and evidence state come from a fresh host snapshot: publication
    /// is unknown rather than assumed, and staleness is measured against the
    /// authoritative current fingerprint.
    #[tokio::test]
    async fn coverage_reports_unknown_publication_and_measured_staleness() {
        let capability = Arc::new(RecordingCapability::new(Vec::new()));
        let fixture = fixture(capability.clone());
        let mut indexed_from_older_bytes = evidence("r1", &fixture.source_id);
        indexed_from_older_bytes.indexed_content_hash = "sha256:older".to_owned();
        capability.set_evidence(vec![indexed_from_older_bytes]);

        let result = fixture
            .service
            .execute_knowledge_search(
                &SemanticAccessContext::Host,
                ExecuteKnowledgeSearchRequestDto {
                    request_id: Uuid::new_v4(),
                    draft: draft(),
                    scope: KnowledgeScopeDto {
                        kind: KnowledgeScopeKindDto::EntireLibrary,
                        workspace_id: fixture.workspace_id,
                        enrolled_root_ids: Vec::new(),
                        folder: None,
                        semantic_source_ids: Vec::new(),
                    },
                    mode: KnowledgeRetrievalModeDto::FullText,
                    intent: Default::default(),
                    options: None,
                },
            )
            .await
            .expect("search");

        assert_eq!(result.evidence[0].stale, Some(true));
        assert!(!result.evidence[0].unavailable);
        assert_eq!(result.coverage.eligible, 1);
        assert_eq!(result.coverage.indexed, None);
        assert_eq!(result.coverage.fingerprinted, 1);
        assert_eq!(result.coverage.stale_evidence, 1);
        assert_eq!(result.coverage.unknown_freshness_evidence, 0);
        assert!(result.coverage.partial);
    }
}
