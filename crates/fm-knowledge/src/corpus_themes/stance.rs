//! Joins vocabulary passages with their stance verdicts (task 0479).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use fm_semantic_worker::corpus_theme_storage::CorpusScope;
use fm_semantic_worker::semantic_storage::precision_estimate;
use fm_transport_dto::{
    ConceptPrecisionEstimateDto, ConceptReviewSampleDto, StanceDto, VerifyConceptHitsOutcomeDto,
    VerifyConceptHitsRequestDto, VerifyConceptHitsResponseDto, VocabularyConceptPassageDto,
    VocabularyThemesResponseDto,
};
use tokio_util::sync::CancellationToken;

use super::CorpusThemeCoordinator;
use super::Labelling;
use crate::error::KnowledgeError;
use crate::llm_gateway::KnowledgeLlm;
use crate::semantic_vocabulary::{SkosConcept, Vocabulary};
use crate::stance::{
    DEFAULT_TOP_N, MAX_TOP_N, StanceCandidate, StanceConcept, StanceService, StanceVerdict,
};

type Verdicts = BTreeMap<String, BTreeMap<String, StanceVerdict>>;

fn preferred(texts: &BTreeMap<String, String>) -> String {
    texts
        .get("nl")
        .or_else(|| texts.get("en"))
        .or_else(|| texts.values().next())
        .cloned()
        .unwrap_or_default()
}

pub(super) fn stance_concept(concept: &SkosConcept) -> StanceConcept {
    let label = preferred(&concept.pref_labels);
    StanceConcept {
        uri: concept.uri.clone(),
        label: if label.is_empty() {
            concept.uri.clone()
        } else {
            label
        },
        definition: preferred(&concept.definitions),
        scope_note: preferred(&concept.scope_notes),
    }
}

/// The verdict to show on a passage: one made for the concept's current texts, or a person's own.
pub(super) fn current<'a>(
    verdicts: &'a Verdicts,
    vocabulary: &Vocabulary,
    passage: &VocabularyConceptPassageDto,
) -> Option<&'a StanceVerdict> {
    let verdict = verdicts
        .get(&passage.original_concept_uri)?
        .get(&passage.chunk_hash)?;
    let concept = vocabulary.concepts.get(&passage.original_concept_uri)?;
    (verdict.overruled || verdict.concept_revision == stance_concept(concept).revision())
        .then_some(verdict)
}

impl CorpusThemeCoordinator {
    /// [`Self::analyze_vocabulary`] with each passage's verdict. A verified vocabulary returns
    /// more passages per concept, so filtering by stance still has something to show.
    #[allow(
        clippy::too_many_arguments,
        reason = "each input is one independently authorized or injected part of the request"
    )]
    pub async fn analyze_vocabulary_with_stance(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        min_confidence: Option<f32>,
        titles: &HashMap<String, String>,
        stance: &StanceService,
        background_labelling: bool,
        cancellation: &CancellationToken,
    ) -> Result<VocabularyThemesResponseDto, KnowledgeError> {
        let verdicts = stance.verdicts(vocabulary.id.as_str())?;
        let labelling = if background_labelling {
            Labelling::Published
        } else {
            Labelling::Now(None)
        };
        let passages = (!verdicts.is_empty()).then_some(MAX_TOP_N);
        let mut response = self
            .analyze_vocabulary_inner(
                scope,
                vocabulary,
                min_confidence,
                titles,
                cancellation,
                labelling,
                passages,
            )
            .await?;
        for concept in response
            .themes
            .iter_mut()
            .flat_map(|themes| &mut themes.concepts)
        {
            for passage in &mut concept.passages {
                passage.stance = current(&verdicts, vocabulary, passage).map(StanceVerdict::to_dto);
            }
        }
        Ok(response)
    }

    /// Starts verifying the best passages of the requested concepts in an authorized scope.
    #[allow(
        clippy::too_many_arguments,
        reason = "each input is one independently authorized or injected part of the request"
    )]
    pub async fn verify_concept_hits(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        titles: &HashMap<String, String>,
        request: &VerifyConceptHitsRequestDto,
        stance: &StanceService,
        llm: Arc<dyn KnowledgeLlm>,
        cancellation: &CancellationToken,
    ) -> Result<VerifyConceptHitsResponseDto, KnowledgeError> {
        let top_n = request.top_n.unwrap_or(DEFAULT_TOP_N);
        if !(1..=MAX_TOP_N).contains(&top_n) {
            return Err(KnowledgeError::InvalidRequest(format!(
                "topN must be between 1 and {MAX_TOP_N}"
            )));
        }
        if request
            .concept_uris
            .iter()
            .any(|uri| !vocabulary.concepts.contains_key(uri))
        {
            return Err(KnowledgeError::InvalidRequest(
                "verification names an unknown vocabulary concept".to_owned(),
            ));
        }
        let profile = llm
            .generation_profile(request.profile_id)
            .map_err(|_| KnowledgeError::NotFound)?;
        if stance.notice_required(
            vocabulary.id.as_str(),
            &profile,
            request.acknowledge_provider,
        )? {
            return Ok(VerifyConceptHitsResponseDto {
                outcome: VerifyConceptHitsOutcomeDto::NeedsNotice,
                provider: Some(profile.name),
                status: stance.status(vocabulary.id.as_str()),
            });
        }
        llm.authorize(profile.id)
            .map_err(|error| KnowledgeError::InvalidRequest(error.to_string()))?;
        let themes = self
            .analyze_vocabulary_with_passages(scope, vocabulary, None, top_n, titles, cancellation)
            .await?;
        let candidates = themes
            .themes
            .into_iter()
            .flat_map(|themes| themes.concepts)
            .filter(|concept| {
                request.concept_uris.is_empty()
                    || request.concept_uris.contains(&concept.concept_uri)
            })
            .flat_map(|concept| concept.passages)
            // A passage the analyst already rejected or moved is not worth a model call.
            .filter(|hit| {
                !hit.chunk_hash.is_empty()
                    && matches!(
                        hit.decision,
                        None | Some(fm_transport_dto::AnalystDecisionKindDto::Confirm)
                    )
            })
            .filter_map(|hit| {
                let concept = vocabulary.concepts.get(&hit.original_concept_uri)?;
                Some(StanceCandidate {
                    concept: stance_concept(concept),
                    chunk_hash: hit.chunk_hash,
                    title: if profile.redact_filenames {
                        String::new()
                    } else {
                        hit.passage.title
                    },
                    text: hit.passage.excerpt,
                })
            })
            .collect();
        let status = stance.start(vocabulary.id.as_str(), candidates, llm, profile)?;
        Ok(VerifyConceptHitsResponseDto {
            outcome: VerifyConceptHitsOutcomeDto::Started,
            provider: None,
            status,
        })
    }
}

/// Attaches verdicts to a review sample. An undecided passage the model calls unrelated counts
/// against the concept's precision estimate (task 0480).
///
/// # Errors
/// [`KnowledgeError::Internal`] when the verdict store cannot be read.
pub fn apply_stance_to_sample(
    sample: &mut ConceptReviewSampleDto,
    vocabulary: &Vocabulary,
    stance: &StanceService,
) -> Result<(), KnowledgeError> {
    let verdicts = stance.verdicts(vocabulary.id.as_str())?;
    let mut unrelated = 0_u64;
    for passage in &mut sample.passages {
        passage.stance = current(&verdicts, vocabulary, passage).map(StanceVerdict::to_dto);
        if passage.decision.is_none()
            && passage
                .stance
                .as_ref()
                .is_some_and(|verdict| verdict.stance == StanceDto::Unrelated)
        {
            unrelated += 1;
        }
    }
    if unrelated > 0 {
        let (confirmed, reviewed) = sample.precision.as_ref().map_or((0, 0), |precision| {
            (precision.confirmed, precision.reviewed)
        });
        sample.precision = precision_estimate(confirmed, reviewed + unrelated).map(|precision| {
            ConceptPrecisionEstimateDto {
                confirmed: precision.confirmed,
                reviewed: precision.reviewed,
                estimate: precision.estimate,
                lower: precision.lower,
                upper: precision.upper,
            }
        });
    }
    Ok(())
}
