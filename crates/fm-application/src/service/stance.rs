//! The `FileManagerService` capabilities for stance verification (task 0479).

use super::*;

impl FileManagerService {
    /// Starts verifying the best passages of a vocabulary's concepts with an LLM profile.
    pub async fn verify_concept_hits(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::VerifyConceptHitsRequestDto,
    ) -> Result<fm_transport_dto::VerifyConceptHitsResponseDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        let (scope, titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        let vocabulary = self
            .vocabularies
            .open()
            .and_then(|store| store.get(&request.vocabulary_id))
            .map_err(|error| {
                ApplicationError::from(crate::semantic_vocabulary::vocabulary_error(error))
            })?;
        self.corpus_themes
            .verify_concept_hits(
                scope,
                &vocabulary,
                &titles,
                &request,
                &self.stance,
                Arc::new(self.llm_profiles.clone()),
                &tokio_util::sync::CancellationToken::new(),
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Progress of the latest verification job of a vocabulary.
    #[must_use]
    pub fn stance_job_status(
        &self,
        request: &fm_transport_dto::StanceJobRequestDto,
    ) -> fm_transport_dto::StanceJobStatusDto {
        self.stance.status(&request.vocabulary_id)
    }

    /// Stops the verification job; verdicts already stored stay.
    pub fn cancel_stance_job(
        &self,
        request: &fm_transport_dto::StanceJobRequestDto,
    ) -> Result<fm_transport_dto::StanceJobStatusDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        Ok(self.stance.cancel(&request.vocabulary_id))
    }

    /// Replaces a model's stance on one passage with the person's own. Returns only the stored
    /// stance: the rationale quotes the passage and is read through an authorized analysis.
    pub async fn overrule_stance(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::OverruleStanceRequestDto,
    ) -> Result<fm_transport_dto::StanceDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        self.resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        Ok(self
            .stance
            .overrule(
                &request.vocabulary_id,
                &request.concept_uri,
                &request.chunk_hash,
                crate::stance::Stance::from_dto(request.stance),
            )?
            .stance
            .to_dto())
    }
}
