use fm_semantic_worker::corpus_themes::{MapPoint, ThemeShare};

use super::*;

fn passage(source: &str) -> ThemePassage {
    ThemePassage {
        chunk_id: "chunk-1".into(),
        document_id: "document-1".into(),
        source_id: source.into(),
        source_position: 4,
        section_path: vec![],
        provenance: "{\"kind\":\"jsonlRecord\",\"line\":42}".into(),
        excerpt: "text".into(),
        distance: 0.0,
    }
}

fn themes() -> CorpusThemes {
    CorpusThemes {
        algorithm_version: "v".into(),
        model_tag: "m".into(),
        index_revision: "rev".into(),
        fingerprint: "fp".into(),
        chunk_count: 1,
        document_count: 1,
        sampled: false,
        fitted_chunks: 1,
        themes: vec![],
        no_theme: NoTheme {
            chunk_count: 1,
            document_count: 1,
            share: 1.0,
            passages: vec![passage("source-a")],
        },
        document_mixtures: vec![DocumentThemeMixture {
            document_id: "document-1".into(),
            source_id: "source-a".into(),
            chunk_count: 1,
            shares: vec![ThemeShare {
                theme: None,
                chunk_count: 1,
                share: 1.0,
            }],
        }],
        mixtures_truncated: false,
        map_points: vec![MapPoint {
            x: 0.5,
            y: -0.5,
            theme: None,
            passage: passage("source-a"),
        }],
        map_sampled: true,
        response_truncated: false,
        map_points_truncated: false,
        centroids_recomputed: 0,
        centroids_reused: 0,
        from_cache: false,
        incremental: false,
    }
}

#[test]
fn dto_carries_host_titles_line_provenance_and_no_worker_identities() {
    let titles = HashMap::from([("source-a".to_owned(), "feed.jsonl".to_owned())]);
    let dto = themes_to_dto(themes(), &titles, &HashMap::new());
    assert_eq!(dto.map_points[0].passage.title, "feed.jsonl");
    assert!(dto.map_points[0].passage.provenance.contains("\"line\":42"));
    assert!(dto.map_sampled);
    assert_eq!(dto.document_mixtures[0].title, "feed.jsonl");
    let json = serde_json::to_string(&dto).unwrap();
    assert!(
        !json.contains("document-1"),
        "opaque worker document ids stay internal"
    );
}

#[test]
fn invalid_facet_storage_failures_are_invalid_requests() {
    let error = CorpusThemeError::from(
        fm_semantic_worker::semantic_storage::StorageError::InvalidFacetFilter(
            fm_semantic_worker::facet_filter::FacetFilterError::Invalid,
        ),
    );
    assert!(matches!(
        theme_error_to_application(CorpusThemeCapabilityError::Worker(error)),
        KnowledgeError::InvalidRequest(_)
    ));
}

#[test]
fn unknown_titles_stay_empty_rather_than_exposing_source_ids_as_names() {
    let dto = themes_to_dto(themes(), &HashMap::new(), &HashMap::new());
    assert_eq!(dto.map_points[0].passage.title, "");
}

mod labelling {
    use std::sync::Mutex;

    use super::*;
    use crate::semantic_vocabulary::import_skos_json;
    use fm_semantic_worker::facet_filter::{FacetFilter, FacetFilterOp, FacetFilterValue};

    const VOCABULARY: &str = r#"{
        "format": "procyon-skos-1", "id": "topics", "name": "Topics",
        "concepts": [
          {"uri": "urn:c:1", "prefLabels": {"nl": "Complot"},
           "altLabels": {"nl": ["Samenzwering"]},
           "definitions": {"nl": "Het idee van een geheim plan"}},
          {"uri": "urn:c:2", "prefLabels": {"nl": "Haat"}}
        ]
    }"#;

    #[derive(Default)]
    struct Fake {
        labelled: Mutex<Vec<(String, Vec<ConceptTexts>)>>,
        label_scopes: Mutex<Vec<CorpusScope>>,
        vocabulary_scopes: Mutex<Vec<CorpusScope>>,
        status_scopes: Mutex<Vec<CorpusScope>>,
        label_error: Mutex<Option<CorpusThemeCapabilityError>>,
        status_error: Mutex<Option<CorpusThemeCapabilityError>>,
        analysed: Mutex<u32>,
    }

    fn empty_themes() -> VocabularyThemes {
        VocabularyThemes {
            vocabulary_id: "topics".into(),
            index_revision: "rev".into(),
            chunk_count: 0,
            document_count: 0,
            matched_chunk_count: 0,
            matched_document_count: 0,
            unmatched_chunk_count: 0,
            labelled: true,
            concepts: Vec::new(),
            map_points: Vec::new(),
            map_sampled: false,
            response_truncated: false,
            map_points_truncated: false,
        }
    }

    #[async_trait]
    impl CorpusThemeCapability for Fake {
        async fn status(
            &self,
            scope: CorpusScope,
        ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError> {
            self.status_scopes.lock().unwrap().push(scope);
            if let Some(error) = self.status_error.lock().unwrap().take() {
                return Err(error);
            }
            Ok(CorpusThemeStatus {
                index_revision: "rev".into(),
                document_count: 0,
                chunk_count: 0,
                model_id: "model".into(),
                profile_too_weak: false,
            })
        }

        async fn analyze(
            &self,
            _: CorpusScope,
            _: CorpusThemeConfig,
            _: &CancellationToken,
        ) -> Result<CorpusThemes, CorpusThemeCapabilityError> {
            Err(CorpusThemeCapabilityError::Unavailable)
        }

        async fn theme_sources(
            &self,
            _: CorpusScope,
            _: Option<u32>,
            _: String,
            _: usize,
            _: &CancellationToken,
        ) -> Result<ThemeSources, CorpusThemeCapabilityError> {
            Err(CorpusThemeCapabilityError::Unavailable)
        }

        async fn vocabulary_themes(
            &self,
            scope: CorpusScope,
            _: String,
            _: Vec<VocabularyConceptNode>,
            _: VocabularyThemeConfig,
            _: &CancellationToken,
        ) -> Result<VocabularyThemes, CorpusThemeCapabilityError> {
            self.vocabulary_scopes.lock().unwrap().push(scope);
            *self.analysed.lock().unwrap() += 1;
            Ok(empty_themes())
        }

        async fn label_vocabulary(
            &self,
            scope: CorpusScope,
            _: String,
            digest: String,
            concepts: Vec<ConceptTexts>,
            _: &CancellationToken,
        ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
            if let Some(error) = self.label_error.lock().unwrap().take() {
                return Err(error);
            }
            self.label_scopes.lock().unwrap().push(scope);
            self.labelled.lock().unwrap().push((digest, concepts));
            Ok(LabellingOutcome {
                generation: 1,
                unchanged: false,
                chunks: 0,
                annotations: 0,
                matched_concepts: 0,
            })
        }

        async fn label_vocabulary_with_progress(
            &self,
            _: CorpusScope,
            _: String,
            _: String,
            _: Vec<ConceptTexts>,
            _: &CancellationToken,
            progress: &mut (dyn FnMut(u64, u64) + Send),
        ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
            progress(1, 2);
            progress(2, 2);
            Ok(LabellingOutcome {
                generation: 1,
                unchanged: false,
                chunks: 2,
                annotations: 0,
                matched_concepts: 0,
            })
        }
    }

    fn scope() -> CorpusScope {
        CorpusScope {
            tenant_id: "tenant".into(),
            library_id: "library".into(),
            source_ids: vec!["source".into()],
            facet_filters: Vec::new(),
        }
    }

    fn sqlite_boundary_filters() -> Vec<FacetFilter> {
        fn selection(
            include: Vec<FacetFilterValue>,
            exclude: Vec<FacetFilterValue>,
        ) -> FacetFilter {
            FacetFilter {
                key: "source".into(),
                op: FacetFilterOp::In,
                value: FacetFilterValue::IncludeExclude { include, exclude },
            }
        }
        let numeric = || FacetFilterValue::Text("1".into());
        let mut filters = (0..12)
            .map(|_| selection(vec![numeric(); 256], vec![numeric(); 256]))
            .collect::<Vec<_>>();
        filters.extend((0..4).map(|_| selection(vec![numeric(); 100], Vec::new())));
        filters.push(selection(vec![numeric(); 4], Vec::new()));
        filters.push(selection(
            vec![numeric(), FacetFilterValue::Text("news".into())],
            Vec::new(),
        ));
        filters
    }

    async fn analyse(
        fake: &Arc<Fake>,
        vocabulary: &Vocabulary,
    ) -> Result<VocabularyThemesResponseDto, KnowledgeError> {
        CorpusThemeCoordinator::new(fake.clone())
            .analyze_vocabulary(
                scope(),
                vocabulary,
                None,
                &HashMap::new(),
                &CancellationToken::new(),
            )
            .await
    }

    #[tokio::test]
    async fn every_analysis_labels_first_with_the_labels_and_definitions_of_the_concepts() {
        let fake = Arc::new(Fake::default());
        let vocabulary = import_skos_json(VOCABULARY).unwrap();
        let response = analyse(&fake, &vocabulary).await.unwrap();
        assert_eq!(response.outcome, CorpusThemeOutcomeDto::Ready);
        assert_eq!(*fake.analysed.lock().unwrap(), 1);
        let labelled = fake.labelled.lock().unwrap();
        let (_, concepts) = &labelled[0];
        assert_eq!(concepts.len(), 2);
        assert_eq!(concepts[0].uri, "urn:c:1");
        assert_eq!(
            concepts[0].texts,
            [
                "Complot",
                "Complot: Het idee van een geheim plan",
                "Samenzwering"
            ]
        );
        assert_eq!(concepts[1].texts, ["Haat"]);
    }

    #[tokio::test]
    async fn host_analysis_forwards_live_labelling_progress() {
        let fake = Arc::new(Fake::default());
        let vocabulary = import_skos_json(VOCABULARY).unwrap();
        let mut observed = Vec::new();
        CorpusThemeCoordinator::new(fake)
            .analyze_vocabulary_with_progress(
                scope(),
                &vocabulary,
                None,
                &HashMap::new(),
                &CancellationToken::new(),
                &mut |done, total| observed.push((done, total)),
            )
            .await
            .unwrap();
        assert_eq!(observed, vec![(1, 2), (2, 2)]);
    }

    #[tokio::test]
    async fn filtered_analysis_labels_the_unfiltered_scope_then_filters_vocabulary_results() {
        let fake = Arc::new(Fake::default());
        let vocabulary = import_skos_json(VOCABULARY).unwrap();
        let filtered = CorpusScope {
            facet_filters: vec![fm_semantic_worker::facet_filter::FacetFilter {
                key: "source".into(),
                op: fm_semantic_worker::facet_filter::FacetFilterOp::Eq,
                value: fm_semantic_worker::facet_filter::FacetFilterValue::Text("news".into()),
            }],
            ..scope()
        };

        CorpusThemeCoordinator::new(fake.clone())
            .analyze_vocabulary(
                filtered.clone(),
                &vocabulary,
                None,
                &HashMap::new(),
                &CancellationToken::new(),
            )
            .await
            .unwrap();

        assert!(
            fake.label_scopes
                .lock()
                .unwrap()
                .first()
                .is_some_and(|scope| scope.facet_filters.is_empty())
        );
        assert_eq!(
            fake.vocabulary_scopes.lock().unwrap().first(),
            Some(&filtered)
        );
    }

    #[tokio::test]
    async fn unavailable_filtered_preflight_prevents_labelling_and_analysis() {
        let fake = Arc::new(Fake::default());
        let vocabulary = import_skos_json(VOCABULARY).unwrap();
        *fake.status_error.lock().unwrap() = Some(CorpusThemeCapabilityError::Unavailable);
        let filtered = CorpusScope {
            facet_filters: vec![FacetFilter {
                key: "source".into(),
                op: FacetFilterOp::Eq,
                value: FacetFilterValue::Text("news".into()),
            }],
            ..scope()
        };

        let error = CorpusThemeCoordinator::new(fake.clone())
            .analyze_vocabulary(
                filtered.clone(),
                &vocabulary,
                None,
                &HashMap::new(),
                &CancellationToken::new(),
            )
            .await
            .expect_err("filtered analysis must fail closed");

        assert!(matches!(error, KnowledgeError::ProviderUnavailable));
        assert_eq!(fake.status_scopes.lock().unwrap().as_slice(), &[filtered]);
        assert!(fake.labelled.lock().unwrap().is_empty());
        assert!(fake.label_scopes.lock().unwrap().is_empty());
        assert_eq!(*fake.analysed.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn oversized_facet_budget_returns_invalid_request_without_labelling() {
        let fake = Arc::new(Fake::default());
        let vocabulary = import_skos_json(VOCABULARY).unwrap();
        let mut filtered = scope();
        filtered.facet_filters = sqlite_boundary_filters();

        let error = CorpusThemeCoordinator::new(fake.clone())
            .analyze_vocabulary(
                filtered,
                &vocabulary,
                None,
                &HashMap::new(),
                &CancellationToken::new(),
            )
            .await
            .expect_err("the host must reject the actual statement budget");
        assert!(matches!(error, KnowledgeError::InvalidRequest(_)));
        assert!(fake.labelled.lock().unwrap().is_empty());
        assert!(fake.label_scopes.lock().unwrap().is_empty());
        assert_eq!(*fake.analysed.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn the_digest_follows_the_concept_texts_and_nothing_else() {
        let fake = Arc::new(Fake::default());
        let vocabulary = import_skos_json(VOCABULARY).unwrap();
        analyse(&fake, &vocabulary).await.unwrap();
        let mut renumbered = vocabulary.clone();
        renumbered.revision += 5;
        analyse(&fake, &renumbered).await.unwrap();
        let edited = import_skos_json(&VOCABULARY.replace("Haat", "Haatzaaien")).unwrap();
        analyse(&fake, &edited).await.unwrap();
        let labelled = fake.labelled.lock().unwrap();
        assert_eq!(labelled[0].0, labelled[1].0);
        assert_ne!(labelled[0].0, labelled[2].0);
    }

    #[tokio::test]
    async fn a_capability_that_cannot_label_still_reports_the_analysis() {
        let fake = Arc::new(Fake::default());
        *fake.label_error.lock().unwrap() = Some(CorpusThemeCapabilityError::Unavailable);
        let vocabulary = import_skos_json(VOCABULARY).unwrap();
        let response = analyse(&fake, &vocabulary).await.unwrap();
        assert_eq!(response.outcome, CorpusThemeOutcomeDto::Ready);
        assert_eq!(*fake.analysed.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn an_empty_scope_is_no_content_and_other_failures_stop_before_the_analysis() {
        let fake = Arc::new(Fake::default());
        let vocabulary = import_skos_json(VOCABULARY).unwrap();
        *fake.label_error.lock().unwrap() = Some(CorpusThemeError::EmptyScope.into());
        let response = analyse(&fake, &vocabulary).await.unwrap();
        assert_eq!(response.outcome, CorpusThemeOutcomeDto::NoContent);
        *fake.label_error.lock().unwrap() = Some(CorpusThemeError::Cancelled.into());
        assert!(analyse(&fake, &vocabulary).await.is_err());
        assert_eq!(*fake.analysed.lock().unwrap(), 0);
    }
}

mod remote_validation {
    use std::time::Duration;

    use super::*;
    use crate::semantic::{
        DocumentIngestion, SemanticCapability, SemanticError, SemanticIngestionJob, SemanticJobId,
        SemanticOperationId, SemanticProgressEvent, SemanticQuery, SemanticScope,
        SemanticSearchResult, SemanticService,
    };

    struct InvalidRequestSemantic;

    #[async_trait]
    impl SemanticCapability for InvalidRequestSemantic {
        async fn health(&self) -> Result<crate::semantic::SemanticHealth, SemanticError> {
            Err(SemanticError::Unavailable)
        }

        async fn ingest(&self, _: DocumentIngestion) -> Result<SemanticJobId, SemanticError> {
            Err(SemanticError::Unavailable)
        }

        async fn query(
            &self,
            _: SemanticQuery,
        ) -> Result<Vec<SemanticSearchResult>, SemanticError> {
            Err(SemanticError::Unavailable)
        }

        async fn ingestion_job(
            &self,
            _: SemanticScope,
            _: SemanticJobId,
        ) -> Result<SemanticIngestionJob, SemanticError> {
            Err(SemanticError::Unavailable)
        }

        async fn events(
            &self,
            _: SemanticScope,
        ) -> Result<Vec<SemanticProgressEvent>, SemanticError> {
            Err(SemanticError::Unavailable)
        }

        async fn corpus_themes(
            &self,
            _: SemanticOperationId,
            _: ThemeRequest,
        ) -> Result<ThemeResponse, SemanticError> {
            Err(SemanticError::InvalidRequest(
                "corpus theme request is malformed".into(),
            ))
        }

        async fn cancel(&self, _: SemanticOperationId) -> Result<bool, SemanticError> {
            Err(SemanticError::Unavailable)
        }

        async fn shutdown(&self, _: Duration) -> Result<(), SemanticError> {
            Err(SemanticError::Unavailable)
        }
    }

    #[tokio::test]
    async fn remote_invalid_requests_remain_invalid_requests() {
        let capability = SemanticCorpusThemeCapability::new(SemanticService::new(Arc::new(
            InvalidRequestSemantic,
        )));
        let scope = CorpusScope {
            tenant_id: "tenant".into(),
            library_id: "library".into(),
            source_ids: vec!["source".into()],
            facet_filters: Vec::new(),
        };

        let error = capability
            .status(scope)
            .await
            .expect_err("the remote malformed request must fail");
        assert!(
            matches!(
                theme_error_to_application(error),
                KnowledgeError::InvalidRequest(_)
            ),
            "a remote InvalidRequest must not become corpusThemesFailed"
        );
    }
}
