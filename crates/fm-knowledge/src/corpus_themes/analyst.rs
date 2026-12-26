use std::collections::HashMap;

use super::dto::{analyst_decision_ack_to_dto, concept_review_sample_to_dto};
use super::{CorpusThemeCoordinator, theme_error_to_application, validate_scope};
use crate::error::KnowledgeError;
use crate::semantic_vocabulary::{Vocabulary, VocabularyCatalog};
use fm_semantic_worker::corpus_theme_storage::CorpusScope;
use fm_semantic_worker::semantic_storage::AnalystDecision;
use fm_semantic_worker::vocabulary_labelling::normalized_text_is_empty;
use fm_transport_dto::{
    AnalystDecisionAckDto, ApplyAnalystExamplesResponseDto, ConceptReviewSampleDto,
};

impl CorpusThemeCoordinator {
    /// Records one analyst decision for a concept that exists in the authoritative vocabulary.
    pub async fn record_analyst_decision(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        decision: AnalystDecision,
    ) -> Result<AnalystDecisionAckDto, KnowledgeError> {
        validate_scope(&scope)?;
        if decision.vocabulary_id != vocabulary.id.as_str()
            || !vocabulary.concepts.contains_key(&decision.concept_uri)
        {
            return Err(KnowledgeError::InvalidRequest(
                "analyst decision names an unknown vocabulary concept".to_owned(),
            ));
        }
        if decision.decision == fm_semantic_worker::semantic_storage::AnalystDecisionKind::Reassign
            && decision.target_concept_uri.as_ref().is_none_or(|target| {
                target == &decision.concept_uri || !vocabulary.concepts.contains_key(target)
            })
        {
            return Err(KnowledgeError::InvalidRequest(
                "analyst reassignment names an unknown target concept".to_owned(),
            ));
        }
        if decision.decision != fm_semantic_worker::semantic_storage::AnalystDecisionKind::Reassign
            && decision.target_concept_uri.is_some()
        {
            return Err(KnowledgeError::InvalidRequest(
                "analyst confirm/reject decision has an unexpected target concept".to_owned(),
            ));
        }
        self.capability
            .record_analyst_decision(scope, decision.vocabulary_id.clone(), decision)
            .await
            .map(analyst_decision_ack_to_dto)
            .map_err(theme_error_to_application)
    }

    /// Draws or re-reads a seeded sample for one authoritative vocabulary concept.
    pub async fn review_concept_sample(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        concept_uri: &str,
        sample_size: Option<usize>,
        seed: Option<String>,
        titles: &HashMap<String, String>,
    ) -> Result<ConceptReviewSampleDto, KnowledgeError> {
        validate_scope(&scope)?;
        if !vocabulary.concepts.contains_key(concept_uri) {
            return Err(KnowledgeError::InvalidRequest(
                "review sample names an unknown vocabulary concept".to_owned(),
            ));
        }
        let seed = seed
            .map(|value| {
                if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(KnowledgeError::InvalidRequest(
                        "review sample seed must be a non-empty ASCII decimal u64".to_owned(),
                    ));
                }
                value.parse::<u64>().map_err(|_| {
                    KnowledgeError::InvalidRequest(
                        "review sample seed must be a non-empty ASCII decimal u64".to_owned(),
                    )
                })
            })
            .transpose()?;
        self.capability
            .review_concept_sample(
                scope,
                vocabulary.id.as_str().to_owned(),
                concept_uri.to_owned(),
                sample_size.unwrap_or(30),
                seed,
            )
            .await
            .map(|sample| concept_review_sample_to_dto(sample, titles))
            .map_err(theme_error_to_application)
    }

    /// Applies all verified Confirm/Reject texts as examples and updates the vocabulary once.
    pub async fn apply_analyst_examples(
        &self,
        catalog: &VocabularyCatalog,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        concept_uri: &str,
    ) -> Result<ApplyAnalystExamplesResponseDto, KnowledgeError> {
        validate_scope(&scope)?;
        if !vocabulary.concepts.contains_key(concept_uri) {
            return Err(KnowledgeError::InvalidRequest(
                "analyst examples name an unknown vocabulary concept".to_owned(),
            ));
        }
        const PAGE_SIZE: usize = 16;
        let mut offset = 0_usize;
        let mut positive = Vec::new();
        let mut negative = Vec::new();
        loop {
            let texts = self
                .capability
                .analyst_examples(
                    scope.clone(),
                    vocabulary.id.as_str().to_owned(),
                    concept_uri.to_owned(),
                    offset,
                    PAGE_SIZE,
                )
                .await
                .map_err(theme_error_to_application)?;
            let count = texts.len();
            for text in texts {
                if text.content.len() > 32 * 1024
                    || text.content.contains('\0')
                    || normalized_text_is_empty(&text.content)
                {
                    return Err(KnowledgeError::InvalidRequest(
                        "an analyst example is not valid bounded concept text".to_owned(),
                    ));
                }
                match text.decision {
                    fm_semantic_worker::semantic_storage::AnalystDecisionKind::Confirm => {
                        positive.push(text.content);
                    }
                    fm_semantic_worker::semantic_storage::AnalystDecisionKind::Reject => {
                        negative.push(text.content);
                    }
                    fm_semantic_worker::semantic_storage::AnalystDecisionKind::Reassign => {}
                }
            }
            offset = offset.saturating_add(count);
            if count < PAGE_SIZE {
                break;
            }
        }
        let applied = catalog
            .add_analyst_examples(vocabulary.id.as_str(), concept_uri, positive, negative)
            .map_err(crate::semantic_vocabulary::vocabulary_error)?;
        let updated = applied.vocabulary;
        let concept = &updated.concepts[concept_uri];
        Ok(ApplyAnalystExamplesResponseDto {
            vocabulary_id: updated.id.as_str().to_owned(),
            concept_uri: concept_uri.to_owned(),
            positive_examples: concept.examples.len() as u64,
            negative_examples: concept.negative_examples.len() as u64,
            skipped_examples: applied.skipped as u64,
            revision: updated.revision,
        })
    }
}
