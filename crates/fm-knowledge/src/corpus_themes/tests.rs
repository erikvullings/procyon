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
        vocabulary_labelled: Mutex<bool>,
    }

    fn empty_themes(labelled: bool) -> VocabularyThemes {
        VocabularyThemes {
            vocabulary_id: "topics".into(),
            index_revision: "rev".into(),
            chunk_count: 0,
            document_count: 0,
            matched_chunk_count: 0,
            matched_document_count: 0,
            unmatched_chunk_count: 0,
            labelled,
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
            Ok(empty_themes(*self.vocabulary_labelled.lock().unwrap()))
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
                ConceptText {
                    kind: ConceptVectorKind::PrefLabel,
                    text: "Complot".into(),
                },
                ConceptText {
                    kind: ConceptVectorKind::Definition,
                    text: "Complot: Het idee van een geheim plan".into(),
                },
                ConceptText {
                    kind: ConceptVectorKind::AltLabel,
                    text: "Samenzwering".into(),
                },
            ]
        );
        assert_eq!(
            concepts[1].texts,
            [ConceptText {
                kind: ConceptVectorKind::PrefLabel,
                text: "Haat".into(),
            }]
        );
    }

    #[test]
    fn concept_texts_embed_examples_and_negative_examples_without_hidden_labels() {
        let vocabulary = import_skos_json(
            r#"{
                "format": "procyon-skos-1", "id": "topics", "name": "Topics",
                "concepts": [{
                    "uri": "urn:c:1",
                    "prefLabels": {"en": "a label"},
                    "example": ["b example"],
                    "hiddenLabel": ["aa hidden"],
                    "procyonNegativeExample": ["c negative"]
                }]
            }"#,
        )
        .unwrap();

        let concepts = concept_texts(&vocabulary);
        assert_eq!(concepts.len(), 1);
        assert_eq!(
            concepts[0].texts,
            [
                ConceptText {
                    kind: ConceptVectorKind::PrefLabel,
                    text: "a label".into(),
                },
                ConceptText {
                    kind: ConceptVectorKind::Example,
                    text: "b example".into(),
                },
                ConceptText {
                    kind: ConceptVectorKind::NegativeExample,
                    text: "c negative".into(),
                },
            ]
        );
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
        assert!(!response.themes.unwrap().labelled);
        assert_eq!(*fake.analysed.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn unavailable_labelling_with_an_active_generation_fails_closed() {
        let fake = Arc::new(Fake::default());
        *fake.label_error.lock().unwrap() = Some(CorpusThemeCapabilityError::Unavailable);
        *fake.vocabulary_labelled.lock().unwrap() = true;
        let vocabulary = import_skos_json(VOCABULARY).unwrap();

        let error = analyse(&fake, &vocabulary)
            .await
            .expect_err("an active generation must not be presented without verified labelling");

        assert!(matches!(error, KnowledgeError::ProviderUnavailable));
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
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::semantic::{
        DocumentIngestion, SemanticCapability, SemanticError, SemanticIngestionJob, SemanticJobId,
        SemanticOperationId, SemanticProgressEvent, SemanticQuery, SemanticScope,
        SemanticSearchResult, SemanticService,
    };
    use fm_semantic_worker::embedding::{
        EmbeddingCacheKey, EmbeddingModelIdentity, VectorNormalization,
    };
    use fm_semantic_worker::semantic_storage::{
        ConceptAnnotation, ConceptAnnotationGeneration, DistanceMetric, LibraryIndexManifest,
        Occurrence, SemanticCatalog, StagedGeneration, StagedRecord,
    };

    #[derive(Default)]
    struct EmbeddingCountingSemantic {
        embedding_calls: AtomicUsize,
        corpus_theme_calls: AtomicUsize,
        multi_vector_labelling: Option<bool>,
        legacy_service: Option<CorpusThemeService>,
    }

    fn scope() -> CorpusScope {
        CorpusScope {
            tenant_id: "tenant".into(),
            library_id: "library".into(),
            source_ids: vec!["source".into()],
            facet_filters: Vec::new(),
        }
    }

    /// A real worker catalog with one published generation made by the legacy labeller.
    fn legacy_service() -> CorpusThemeService {
        let identity = EmbeddingModelIdentity {
            model_id: "model".into(),
            model_revision: "revision".into(),
            tokenizer: "tokenizer".into(),
            dimensions: 1,
            max_input_tokens: 128,
        };
        let directory = tempfile::tempdir().unwrap().keep();
        let catalog = SemanticCatalog::open(directory.join("catalog.sqlite")).unwrap();
        catalog
            .register_library(
                "tenant",
                "library",
                &LibraryIndexManifest {
                    zvec_schema_version: 1,
                    dimensions: 1,
                    distance_metric: DistanceMetric::Cosine,
                    model_revision: identity.model_revision.clone(),
                    tokenizer: identity.tokenizer.clone(),
                    embedding_preprocessing: "unicode-default-case-fold/1".into(),
                    normalization: VectorNormalization::L2,
                    chunker_version: "structural/2".into(),
                    converter_version: "text/1".into(),
                },
            )
            .unwrap();
        let content = "legacy passage with enough prose for corpus analysis".to_owned();
        let occurrence = Occurrence {
            occurrence_id: "occurrence-document".into(),
            source_id: "source".into(),
            root_id: "root".into(),
            workspace_id: None,
            media_type: "text/plain".into(),
            modified_at_ms: 1_000,
            available: true,
            provenance: "source".into(),
        };
        let record = StagedRecord {
            record_id: "document-g1-c0".into(),
            occurrence_id: occurrence.occurrence_id.clone(),
            cache_key: EmbeddingCacheKey::calculate(
                &content,
                &identity,
                "unicode-default-case-fold/1",
                "structural/2",
            ),
            vector: vec![1.0],
            record_kind: "chunk".into(),
            excerpt: content.clone(),
            content: content.clone(),
            token_count: 2,
            section_path: vec!["section".into()],
            structural_role: "body".into(),
            record_line: Some(1),
            facets: Vec::new(),
            provenance: "source".into(),
            source_position: 0,
            generated: false,
            concept_id: None,
        };
        catalog
            .stage_generation(&StagedGeneration {
                tenant_id: "tenant".into(),
                library_id: "library".into(),
                document_id: "document".into(),
                content_hash: "hash".into(),
                source_complete: true,
                pdf_image_skipped_pages: None,
                generation: 1,
                occurrences: vec![occurrence],
                records: vec![record],
            })
            .unwrap();
        catalog
            .publish_generation("tenant", "library", "document", 1)
            .unwrap();
        catalog
            .stage_concept_annotations(&ConceptAnnotationGeneration {
                tenant_id: "tenant".into(),
                library_id: "library".into(),
                vocabulary_id: "topics".into(),
                generation: 1,
                annotations: vec![ConceptAnnotation {
                    record_id: "document-g1-c0".into(),
                    concept_uri: "urn:c:1".into(),
                    confidence: 0.9,
                    supporting_chunk_ids: Vec::new(),
                }],
            })
            .unwrap();
        catalog
            .publish_concept_annotations("tenant", "library", "topics", 1)
            .unwrap();
        CorpusThemeService::new(catalog, identity)
    }

    #[async_trait]
    impl SemanticCapability for EmbeddingCountingSemantic {
        async fn supports_multi_vector_labelling(&self) -> Result<bool, SemanticError> {
            Ok(self.multi_vector_labelling.unwrap_or(true))
        }

        async fn text_embeddings(
            &self,
            inputs: &[String],
            _: bool,
            _: &str,
        ) -> Result<(String, Vec<Vec<f32>>), SemanticError> {
            self.embedding_calls.fetch_add(1, Ordering::Relaxed);
            if inputs.is_empty() {
                Ok(("model".into(), Vec::new()))
            } else {
                Err(SemanticError::Unavailable)
            }
        }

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

        async fn corpus_themes(
            &self,
            _: SemanticOperationId,
            request: ThemeRequest,
        ) -> Result<ThemeResponse, SemanticError> {
            self.corpus_theme_calls.fetch_add(1, Ordering::Relaxed);
            let Some(service) = &self.legacy_service else {
                return Err(SemanticError::Unavailable);
            };
            let ThemeRequest::Concepts {
                scope,
                vocabulary_id,
                hierarchy,
                config,
            } = request
            else {
                return Err(SemanticError::Unavailable);
            };
            let themes = service
                .analyze_vocabulary(
                    &scope,
                    &vocabulary_id,
                    &hierarchy,
                    &config,
                    &CancellationToken::new(),
                )
                .map_err(|error| SemanticError::WorkerFailure(error.to_string()))?;
            Ok(ThemeResponse::Concepts(Box::new(themes)))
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

        async fn cancel(&self, _: SemanticOperationId) -> Result<bool, SemanticError> {
            Err(SemanticError::Unavailable)
        }

        async fn shutdown(&self, _: Duration) -> Result<(), SemanticError> {
            Err(SemanticError::Unavailable)
        }
    }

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
    async fn host_rejects_repeated_uri_over_vector_bound_before_embedding() {
        let semantic = Arc::new(EmbeddingCountingSemantic::default());
        let capability = SemanticCorpusThemeCapability::new(SemanticService::new(semantic.clone()));
        let concepts = vec![ConceptTexts {
            uri: "urn:c:1".into(),
            texts: vec![
                ConceptText {
                    kind: ConceptVectorKind::PrefLabel,
                    text: "label".into(),
                };
                MAX_LABEL_VECTORS + 1
            ],
        }];

        let error = capability
            .label_vocabulary(
                scope(),
                "topics".into(),
                "digest".into(),
                concepts,
                &CancellationToken::new(),
            )
            .await
            .expect_err("the host must reject the vector bound before embedding");

        assert!(matches!(
            error,
            CorpusThemeCapabilityError::Worker(CorpusThemeError::InvalidConfiguration)
        ));
        assert_eq!(semantic.embedding_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn host_rejects_total_vector_bound_with_distinct_uris_before_embedding() {
        let semantic = Arc::new(EmbeddingCountingSemantic::default());
        let capability = SemanticCorpusThemeCapability::new(SemanticService::new(semantic.clone()));
        let per_concept = MAX_LABEL_VECTORS_PER_CONCEPT - 1;
        let concept_count = MAX_LABEL_VECTORS / per_concept + 1;
        let concepts = (0..concept_count)
            .map(|index| ConceptTexts {
                uri: format!("urn:c:{index}"),
                texts: vec![
                    ConceptText {
                        kind: ConceptVectorKind::PrefLabel,
                        text: "label".into(),
                    };
                    per_concept
                ],
            })
            .collect::<Vec<_>>();
        assert!(concepts.len() <= MAX_LABEL_CONCEPTS);
        assert!(
            concepts
                .iter()
                .all(|concept| concept.texts.len() <= MAX_LABEL_VECTORS_PER_CONCEPT)
        );
        assert!(
            concepts
                .iter()
                .map(|concept| concept.texts.len())
                .sum::<usize>()
                > MAX_LABEL_VECTORS
        );

        let error = capability
            .label_vocabulary(
                scope(),
                "topics".into(),
                "digest".into(),
                concepts,
                &CancellationToken::new(),
            )
            .await
            .expect_err("distinct URIs must not bypass the total vector bound");

        assert!(matches!(
            error,
            CorpusThemeCapabilityError::Worker(CorpusThemeError::InvalidConfiguration)
        ));
        assert_eq!(semantic.embedding_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn old_worker_capability_rejects_labelling_before_embedding() {
        let semantic = Arc::new(EmbeddingCountingSemantic {
            multi_vector_labelling: Some(false),
            ..Default::default()
        });
        let capability = SemanticCorpusThemeCapability::new(SemanticService::new(semantic.clone()));
        let concepts = vec![ConceptTexts {
            uri: "urn:c:1".into(),
            texts: vec![ConceptText {
                kind: ConceptVectorKind::PrefLabel,
                text: "label".into(),
            }],
        }];

        let error = capability
            .label_vocabulary(
                scope(),
                "topics".into(),
                "digest".into(),
                concepts,
                &CancellationToken::new(),
            )
            .await
            .expect_err("an old worker must reject multi-vector labelling");

        assert!(matches!(
            error,
            CorpusThemeCapabilityError::LabellingUnsupported
        ));
        assert_eq!(semantic.embedding_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn old_worker_cannot_present_a_published_legacy_generation_after_labelling_is_unavailable()
     {
        let service = legacy_service();
        let hierarchy = [VocabularyConceptNode {
            uri: "urn:c:1".into(),
            broader: Vec::new(),
        }];
        let legacy = service
            .analyze_vocabulary(
                &scope(),
                "topics",
                &hierarchy,
                &VocabularyThemeConfig::default(),
                &CancellationToken::new(),
            )
            .unwrap();
        assert!(legacy.labelled);
        assert_eq!(legacy.matched_chunk_count, 1);

        let semantic = Arc::new(EmbeddingCountingSemantic {
            multi_vector_labelling: Some(false),
            legacy_service: Some(service),
            ..Default::default()
        });
        let capability = SemanticCorpusThemeCapability::new(SemanticService::new(semantic.clone()));
        let coordinator = CorpusThemeCoordinator::new(Arc::new(capability));
        let vocabulary = crate::semantic_vocabulary::import_skos_json(
            r#"{
                "format": "procyon-skos-1", "id": "topics", "name": "Topics",
                "concepts": [{"uri": "urn:c:1", "prefLabels": {"nl": "Complot"}}]
            }"#,
        )
        .unwrap();

        let error = coordinator
            .analyze_vocabulary(
                scope(),
                &vocabulary,
                None,
                &HashMap::new(),
                &CancellationToken::new(),
            )
            .await
            .expect_err(
                "the published /1 generation must not be presented as a current /2 analysis",
            );

        assert!(matches!(error, KnowledgeError::ProviderUnavailable));
        assert_eq!(semantic.corpus_theme_calls.load(Ordering::Relaxed), 0);
        assert_eq!(semantic.embedding_calls.load(Ordering::Relaxed), 0);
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
