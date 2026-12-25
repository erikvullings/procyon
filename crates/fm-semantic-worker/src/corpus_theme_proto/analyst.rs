use fm_semantic_protocol::v1;

use super::{passage_from_wire, passage_to_wire, required};
use crate::corpus_theme_ipc::ThemeWireError;
use crate::semantic_storage::AnalystDecisionKind;
use crate::vocabulary_themes::ConceptPassage;

pub(super) fn analyst_decision_kind_to_wire(kind: AnalystDecisionKind) -> i32 {
    match kind {
        AnalystDecisionKind::Confirm => v1::AnalystDecisionKind::Confirm as i32,
        AnalystDecisionKind::Reject => v1::AnalystDecisionKind::Reject as i32,
        AnalystDecisionKind::Reassign => v1::AnalystDecisionKind::Reassign as i32,
    }
}

pub(super) fn analyst_decision_kind_from_wire(
    value: i32,
) -> Result<AnalystDecisionKind, ThemeWireError> {
    match v1::AnalystDecisionKind::try_from(value).map_err(|_| ThemeWireError::Malformed)? {
        v1::AnalystDecisionKind::Confirm => Ok(AnalystDecisionKind::Confirm),
        v1::AnalystDecisionKind::Reject => Ok(AnalystDecisionKind::Reject),
        v1::AnalystDecisionKind::Reassign => Ok(AnalystDecisionKind::Reassign),
        v1::AnalystDecisionKind::Unspecified => Err(ThemeWireError::Malformed),
    }
}

pub(super) fn concept_passage_to_wire(passage: ConceptPassage) -> v1::ConceptPassage {
    v1::ConceptPassage {
        confidence: passage.confidence,
        passage: Some(passage_to_wire(passage.passage)),
        chunk_hash: passage.chunk_hash,
        decision: passage.decision.map(analyst_decision_kind_to_wire),
        original_concept_uri: passage.original_concept_uri,
    }
}

pub(super) fn concept_passage_from_wire(
    passage: v1::ConceptPassage,
) -> Result<ConceptPassage, ThemeWireError> {
    Ok(ConceptPassage {
        confidence: passage.confidence,
        passage: passage_from_wire(required(passage.passage)?),
        chunk_hash: passage.chunk_hash,
        original_concept_uri: passage.original_concept_uri,
        decision: passage
            .decision
            .map(analyst_decision_kind_from_wire)
            .transpose()?,
    })
}
