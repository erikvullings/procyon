//! The capability over the semantic worker's IPC connection.

use super::*;

#[async_trait]
impl CorpusThemeCapability for SemanticCorpusThemeCapability {
    async fn status(
        &self,
        scope: CorpusScope,
    ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError> {
        match self.call(ThemeRequest::Status { scope }, None).await? {
            ThemeResponse::Status(status) => Ok(status),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn analyze(
        &self,
        scope: CorpusScope,
        config: CorpusThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<CorpusThemes, CorpusThemeCapabilityError> {
        match self
            .call(ThemeRequest::Analyze { scope, config }, Some(cancellation))
            .await?
        {
            ThemeResponse::Themes(themes) => Ok(*themes),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn theme_sources(
        &self,
        scope: CorpusScope,
        theme: Option<u32>,
        fingerprint: String,
        limit: usize,
        cancellation: &CancellationToken,
    ) -> Result<ThemeSources, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::Sources {
                    scope,
                    theme,
                    fingerprint,
                    limit,
                },
                Some(cancellation),
            )
            .await?
        {
            ThemeResponse::Sources(sources) => Ok(sources),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn vocabulary_themes(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        config: VocabularyThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<VocabularyThemes, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::Concepts {
                    scope,
                    vocabulary_id,
                    hierarchy,
                    config,
                },
                Some(cancellation),
            )
            .await?
        {
            ThemeResponse::Concepts(themes) => Ok(*themes),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn label_vocabulary(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        cancellation: &CancellationToken,
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        self.label_vocabulary_with_progress(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            cancellation,
            &mut |_, _| {},
        )
        .await
    }

    async fn label_vocabulary_with_progress(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        self.label_vocabulary_request(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            Vec::new(),
            LabellingConfig::default(),
            cancellation,
            progress,
        )
        .await
    }

    async fn label_vocabulary_with_options(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        lexical_labels: Vec<ConceptLexicalLabel>,
        config: LabellingConfig,
        cancellation: &CancellationToken,
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        self.label_vocabulary_request(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            lexical_labels,
            config,
            cancellation,
            &mut |_, _| {},
        )
        .await
    }

    async fn label_vocabulary_with_progress_and_options(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        lexical_labels: Vec<ConceptLexicalLabel>,
        config: LabellingConfig,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        self.label_vocabulary_request(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            lexical_labels,
            config,
            cancellation,
            progress,
        )
        .await
    }
    async fn record_analyst_decision(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        decision: AnalystDecision,
    ) -> Result<AnalystDecisionAck, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::RecordAnalystDecision {
                    scope,
                    vocabulary_id,
                    decision,
                },
                None,
            )
            .await?
        {
            ThemeResponse::AnalystDecision(ack) => Ok(ack),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn analyst_examples(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        concept_uri: String,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<VerifiedAnalystText>, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::AnalystExamples {
                    scope,
                    vocabulary_id,
                    concept_uri,
                    offset,
                    limit,
                },
                None,
            )
            .await?
        {
            ThemeResponse::AnalystExamples(texts) => Ok(texts),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn chunk_evidence(
        &self,
        scope: CorpusScope,
        chunk_id: String,
        concept: Option<(String, String)>,
    ) -> Result<Option<ChunkEvidence>, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::ChunkEvidence {
                    scope,
                    chunk_id,
                    concept,
                },
                None,
            )
            .await?
        {
            ThemeResponse::Evidence(evidence) => Ok(evidence.map(|evidence| *evidence)),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn theme_gaps(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        fingerprint: String,
    ) -> Result<Vec<ThemeGap>, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::Gaps {
                    scope,
                    vocabulary_id,
                    fingerprint,
                },
                None,
            )
            .await?
        {
            ThemeResponse::Gaps(gaps) => Ok(gaps),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn nearest_concept(
        &self,
        concepts: Vec<ConceptTexts>,
        passages: Vec<String>,
    ) -> Result<Option<usize>, CorpusThemeCapabilityError> {
        let model = self
            .semantic
            .text_embedding_model()
            .await
            .map_err(embedding_error)?;
        let embedded = self
            .embed_concepts(&model, &concepts, &CancellationToken::new())
            .await?;
        let passages = self
            .semantic
            .embed_text(&passages, false, &model)
            .await
            .map_err(embedding_error)?;
        Ok(gaps::nearest(&concepts, &embedded, &passages))
    }

    async fn concept_analysis(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        query: ConceptAnalysisQuery,
    ) -> Result<ConceptAnalysis, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::ConceptAnalysis {
                    scope,
                    vocabulary_id,
                    hierarchy,
                    query,
                },
                None,
            )
            .await?
        {
            ThemeResponse::Analysis(analysis) => Ok(*analysis),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn concept_records(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        query: ConceptRecordsQuery,
    ) -> Result<ConceptRecords, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::ConceptRecords {
                    scope,
                    vocabulary_id,
                    hierarchy,
                    query,
                },
                None,
            )
            .await?
        {
            ThemeResponse::Records(records) => Ok(*records),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn best_sentence(
        &self,
        concept: ConceptTexts,
        sentences: Vec<String>,
    ) -> Result<Option<usize>, CorpusThemeCapabilityError> {
        let model = self
            .semantic
            .text_embedding_model()
            .await
            .map_err(embedding_error)?;
        let concept = self
            .embed_concepts(&model, &[concept], &CancellationToken::new())
            .await?;
        let embedded = self
            .semantic
            .embed_text(&sentences, false, &model)
            .await
            .map_err(embedding_error)?;
        Ok(records::closest(&concept, &embedded))
    }

    async fn review_concept_sample(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        concept_uri: String,
        sample_size: usize,
        seed: Option<u64>,
    ) -> Result<ConceptReviewSample, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::ConceptReviewSample {
                    scope,
                    vocabulary_id,
                    concept_uri,
                    sample_size,
                    seed,
                },
                None,
            )
            .await?
        {
            ThemeResponse::ConceptReviewSample(sample) => Ok(sample),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }
}
