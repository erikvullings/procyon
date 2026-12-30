//! The `FileManagerService` capabilities for message-level concept results (task 0482).

use fm_transport_dto::{
    BestSentenceDto, BestSentenceRequestDto, ConceptAnalysisDto, ConceptAnalysisRequestDto,
    ConceptRecordsDto, ConceptRecordsRequestDto,
};

use super::*;

impl FileManagerService {
    /// The records carrying a concept in an authorized scope, or one of them opened.
    pub async fn concept_records(
        &self,
        access: &SemanticAccessContext,
        request: ConceptRecordsRequestDto,
    ) -> Result<ConceptRecordsDto, ApplicationError> {
        let (scope, titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        let vocabulary = self.device_vocabulary(&request.vocabulary_id)?;
        self.corpus_themes
            .concept_records(scope, &vocabulary, &request, &titles, &self.stance)
            .await
            .map_err(ApplicationError::from)
    }

    /// A vocabulary's matches over time, sources and each other (task 0481).
    pub async fn concept_analysis(
        &self,
        access: &SemanticAccessContext,
        request: ConceptAnalysisRequestDto,
    ) -> Result<ConceptAnalysisDto, ApplicationError> {
        let (scope, _) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        let vocabulary = self.device_vocabulary(&request.vocabulary_id)?;
        self.corpus_themes
            .concept_analysis(scope, &vocabulary, &request, &self.stance)
            .await
            .map_err(ApplicationError::from)
    }

    /// The sentence of a passage closest to a concept, scored by the local embedding model.
    pub async fn best_sentence(
        &self,
        access: &SemanticAccessContext,
        request: BestSentenceRequestDto,
    ) -> Result<BestSentenceDto, ApplicationError> {
        self.authorized_semantic_status(access).await?;
        let vocabulary = self.device_vocabulary(&request.vocabulary_id)?;
        Ok(BestSentenceDto {
            sentence: self
                .corpus_themes
                .best_sentence(&vocabulary, &request.concept_uri, &request.text)
                .await?,
        })
    }

    pub(super) fn device_vocabulary(
        &self,
        vocabulary_id: &str,
    ) -> Result<crate::semantic_vocabulary::Vocabulary, ApplicationError> {
        self.vocabularies
            .open()
            .and_then(|store| store.get(vocabulary_id))
            .map_err(|error| {
                ApplicationError::from(crate::semantic_vocabulary::vocabulary_error(error))
            })
    }
}
