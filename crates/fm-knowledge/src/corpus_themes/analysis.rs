//! Aggregates over a vocabulary's matches, honouring the view's stance filter (task 0481).

use std::collections::{BTreeMap, BTreeSet};

use fm_semantic_worker::concept_analysis::{
    ConceptAnalysis, ConceptAnalysisQuery, EXCLUDED_HASH_CHARS, ExcludedHits, TimeBucket, Volume,
};
use fm_transport_dto::{
    ConceptAnalysisDto, ConceptAnalysisRequestDto, ConceptPairDto, ConceptVolumeDto,
    EmergingConceptDto, PeriodDto, RecordVolumeDto, SourceRowDto, StanceFilterDto,
    TimelinePointDto,
};

use super::dto::concept_label;
use super::records::hierarchy_of;
use super::*;
use crate::stance::{Stance, StanceService};

pub(super) fn period_of(period: Option<PeriodDto>) -> Option<(i64, i64)> {
    period.map(|period| (period.from_ms, period.to_ms))
}

/// The hits whose current verdict disagrees with the filter.
pub(super) fn excluded_hits(
    stance: &StanceService,
    vocabulary: &Vocabulary,
    filter: Option<StanceFilterDto>,
) -> Result<ExcludedHits, KnowledgeError> {
    let Some(filter) = filter else {
        return Ok(ExcludedHits::new());
    };
    let wanted = match filter {
        StanceFilterDto::Promotes => Some(Stance::Promotes),
        StanceFilterDto::NeutralReport => Some(Stance::NeutralReport),
        StanceFilterDto::Refutes => Some(Stance::Refutes),
        StanceFilterDto::Unrelated => Some(Stance::Unrelated),
        StanceFilterDto::Unverified => None,
    };
    let mut excluded = ExcludedHits::new();
    for (concept_uri, verdicts) in stance.verdicts(vocabulary.id.as_str())? {
        let Some(concept) = vocabulary.concepts.get(&concept_uri) else {
            continue;
        };
        let revision = super::stance::stance_concept(concept).revision();
        let hashes: BTreeSet<String> = verdicts
            .into_iter()
            .filter(|(_, verdict)| {
                (verdict.overruled || verdict.concept_revision == revision)
                    && Some(verdict.stance) != wanted
            })
            .filter_map(|(hash, _)| hash.get(..EXCLUDED_HASH_CHARS).map(str::to_owned))
            .collect();
        if !hashes.is_empty() {
            excluded.insert(concept_uri, hashes);
        }
    }
    Ok(excluded)
}

fn volume(volume: Volume) -> RecordVolumeDto {
    RecordVolumeDto {
        records: volume.records,
        weight: volume.weight,
    }
}

fn to_dto(found: ConceptAnalysis, vocabulary: &Vocabulary) -> ConceptAnalysisDto {
    let mut labels = BTreeMap::new();
    let mut named = |uri: String| {
        if let Some(concept) = vocabulary.concepts.get(&uri) {
            labels
                .entry(uri.clone())
                .or_insert_with(|| concept_label(concept));
        }
        uri
    };
    let concepts = found
        .concepts
        .into_iter()
        .map(|concept| ConceptVolumeDto {
            concept_uri: named(concept.concept_uri),
            volume: volume(concept.volume),
        })
        .collect();
    let pairs = found
        .pairs
        .into_iter()
        .map(|pair| ConceptPairDto {
            first: named(pair.first),
            second: named(pair.second),
            records: pair.records,
            lift: pair.lift,
        })
        .collect();
    let emerging = found
        .emerging
        .into_iter()
        .map(|concept| EmergingConceptDto {
            concept_uri: named(concept.concept_uri),
            records: concept.records,
            share: concept.share,
            baseline: concept.baseline,
        })
        .collect();
    ConceptAnalysisDto {
        bucket: match found.bucket {
            TimeBucket::Day => "day",
            TimeBucket::Week => "week",
            TimeBucket::Month => "month",
        }
        .to_owned(),
        timeline: found
            .timeline
            .into_iter()
            .map(|point| TimelinePointDto {
                start_ms: point.start_ms,
                concept_uri: point.concept_uri,
                volume: volume(point.volume),
            })
            .collect(),
        concepts,
        sources: found
            .sources
            .into_iter()
            .map(|row| SourceRowDto {
                source: row.source,
                total: volume(row.total),
                cells: row
                    .cells
                    .into_iter()
                    .map(|cell| ConceptVolumeDto {
                        concept_uri: cell.concept_uri,
                        volume: volume(cell.volume),
                    })
                    .collect(),
            })
            .collect(),
        pairs,
        emerging,
        latest_bucket_ms: found.latest_bucket_ms,
        matching_records: found.matching_records,
        undated_records: found.undated_records,
        numeric_keys: found.numeric_keys,
        labels,
    }
}

impl CorpusThemeCoordinator {
    /// Counts a vocabulary's matches over time, sources and each other.
    ///
    /// # Errors
    /// [`KnowledgeError`] for an unknown focus, an unreadable verdict store or a worker failure.
    pub async fn concept_analysis(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        request: &ConceptAnalysisRequestDto,
        stance: &StanceService,
    ) -> Result<ConceptAnalysisDto, KnowledgeError> {
        validate_scope(&scope)?;
        if request
            .focus
            .as_ref()
            .is_some_and(|focus| !vocabulary.concepts.contains_key(focus))
        {
            return Err(KnowledgeError::InvalidRequest(
                "analysis names an unknown vocabulary concept".to_owned(),
            ));
        }
        let query = ConceptAnalysisQuery {
            focus: request.focus.clone(),
            period: period_of(request.period),
            weight_key: request.weight_key.clone(),
            excluded: excluded_hits(stance, vocabulary, request.stance)?,
        };
        let found = self
            .capability
            .concept_analysis(
                scope,
                vocabulary.id.as_str().to_owned(),
                hierarchy_of(vocabulary),
                query,
            )
            .await
            .map_err(theme_error_to_application)?;
        Ok(to_dto(found, vocabulary))
    }
}
