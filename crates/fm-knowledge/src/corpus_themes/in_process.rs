use super::*;

#[async_trait]
impl CorpusThemeCapability for CorpusThemeService {
    async fn status(
        &self,
        scope: CorpusScope,
    ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || service.status(&scope))
            .await
            .map_err(|_| CorpusThemeError::Cancelled)?
            .map_err(CorpusThemeCapabilityError::from)
    }

    async fn analyze(
        &self,
        scope: CorpusScope,
        config: CorpusThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<CorpusThemes, CorpusThemeCapabilityError> {
        let service = self.clone();
        // Dropping this future (a disconnected client) cancels the CPU-bound work.
        let token = cancellation.child_token();
        let _guard = token.clone().drop_guard();
        tokio::task::spawn_blocking(move || service.analyze(&scope, &config, &token))
            .await
            .map_err(|_| CorpusThemeError::Cancelled)?
            .map_err(CorpusThemeCapabilityError::from)
    }

    async fn theme_sources(
        &self,
        scope: CorpusScope,
        theme: Option<u32>,
        fingerprint: String,
        limit: usize,
        cancellation: &CancellationToken,
    ) -> Result<ThemeSources, CorpusThemeCapabilityError> {
        let service = self.clone();
        let token = cancellation.child_token();
        let _guard = token.clone().drop_guard();
        tokio::task::spawn_blocking(move || {
            service.theme_sources(&scope, theme, &fingerprint, limit, &token)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn vocabulary_themes(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        config: VocabularyThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<VocabularyThemes, CorpusThemeCapabilityError> {
        let service = self.clone();
        let token = cancellation.child_token();
        let _guard = token.clone().drop_guard();
        tokio::task::spawn_blocking(move || {
            service.analyze_vocabulary(&scope, &vocabulary_id, &hierarchy, &config, &token)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn record_analyst_decision(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        decision: AnalystDecision,
    ) -> Result<AnalystDecisionAck, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.record_analyst_decision(&scope, &vocabulary_id, &decision)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn analyst_examples(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        concept_uri: String,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<VerifiedAnalystText>, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.analyst_examples(&scope, &vocabulary_id, &concept_uri, offset, limit)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn chunk_evidence(
        &self,
        scope: CorpusScope,
        chunk_id: String,
        concept: Option<(String, String)>,
    ) -> Result<Option<ChunkEvidence>, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.chunk_evidence(
                &scope,
                &chunk_id,
                concept
                    .as_ref()
                    .map(|(vocabulary, concept)| (vocabulary.as_str(), concept.as_str())),
            )
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn theme_gaps(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        fingerprint: String,
    ) -> Result<Vec<ThemeGap>, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.theme_gaps(
                &scope,
                &vocabulary_id,
                &fingerprint,
                &CancellationToken::new(),
            )
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn concept_analysis(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        query: ConceptAnalysisQuery,
    ) -> Result<ConceptAnalysis, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.concept_analysis(&scope, &vocabulary_id, &hierarchy, &query)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn concept_records(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        query: ConceptRecordsQuery,
    ) -> Result<ConceptRecords, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.concept_records(&scope, &vocabulary_id, &hierarchy, &query)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn review_concept_sample(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        concept_uri: String,
        sample_size: usize,
        seed: Option<u64>,
    ) -> Result<ConceptReviewSample, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || {
            service.review_concept_sample(&scope, &vocabulary_id, &concept_uri, sample_size, seed)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }
}
