//! Gaps between discovered themes and a vocabulary (task 0486).

use super::*;
use fm_knowledge::corpus_themes::earlier_proposal;
use fm_transport_dto::{
    ProposeThemeConceptRequestDto, ProposedConceptDto, ThemeGapsDto, ThemeGapsRequestDto,
};
use tokio_util::sync::CancellationToken;

impl FileManagerService {
    /// The themes of an analysis, those a vocabulary covers least first.
    pub async fn get_theme_gaps(
        &self,
        access: &SemanticAccessContext,
        request: ThemeGapsRequestDto,
    ) -> Result<ThemeGapsDto, ApplicationError> {
        let (scope, titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        let vocabulary = self.device_vocabulary(&request.vocabulary_id)?;
        self.corpus_themes
            .theme_gaps(
                scope,
                &vocabulary,
                request.fingerprint,
                &titles,
                &CancellationToken::new(),
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Queues one uncovered theme as a concept for the person to review.
    pub async fn propose_theme_concept(
        &self,
        access: &SemanticAccessContext,
        request: ProposeThemeConceptRequestDto,
    ) -> Result<ProposedConceptDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        let (scope, _titles) = self
            .resolve_corpus_theme_scope(access, &request.analysis.scope, &request.analysis.facets)
            .await?;
        let vocabulary = self.device_vocabulary(&request.analysis.vocabulary_id)?;
        let candidate = self
            .corpus_themes
            .concept_proposal(
                scope,
                &vocabulary,
                request.analysis.fingerprint,
                request.theme,
                &request.label,
                &CancellationToken::new(),
            )
            .await?;
        let earlier = earlier_proposal(&vocabulary, &candidate);
        let shown = earlier.unwrap_or(&candidate);
        let proposed = ProposedConceptDto {
            candidate_id: shown.id.clone(),
            status: crate::semantic_vocabulary::candidate_status_to_dto(shown.status),
            broader_label: shown
                .broader
                .as_ref()
                .and_then(|uri| vocabulary.concepts.get(uri))
                .and_then(|concept| {
                    concept
                        .pref_labels
                        .get("nl")
                        .or_else(|| concept.pref_labels.get("en"))
                        .or_else(|| concept.pref_labels.values().next())
                        .cloned()
                }),
        };
        if earlier.is_none() {
            self.vocabularies
                .open()
                .and_then(|store| {
                    store.update(&request.analysis.vocabulary_id, |vocabulary| {
                        vocabulary.queue_candidate(candidate)
                    })
                })
                .map_err(crate::semantic_vocabulary::vocabulary_error)
                .map_err(ApplicationError::from)?;
        }
        Ok(proposed)
    }
}
