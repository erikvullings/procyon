use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::semantic_storage::{CatalogReader, QueryEvidence};

use super::types::{
    AUTHORIZATION_BATCH_SIZE, FusedCandidate, KnowledgeEvidence, KnowledgeQuery,
    KnowledgeRetrievalError, KnowledgeRetrievalPolicy, KnowledgeRetrievalRequest,
    KnowledgeRetrievalScope, KnowledgeRoute, MAX_ALLOWED_SOURCES, MAX_QUERY_BYTES,
    MAX_RESTRICTED_CANDIDATE_PAGE, MAX_RESTRICTED_OVERFETCH_FACTOR, MAX_RETRIEVAL_SCOPES,
    MAX_SOURCE_QUERIES, RankContribution, RankedCandidateList, RouteFallbackReason, TracedEvidence,
    TracedQuery,
};

/// Fuses independent scope, route, and query rankings with deterministic
/// reciprocal-rank fusion.
///
/// Only rank positions are combined. A candidate contributes at most one rank
/// per source query and route — its best one — no matter how many lists or
/// scopes returned it, so neither a repeated identity inside one list nor an
/// overlap between two scopes can inflate its own fused score.
#[must_use]
pub fn fuse_ranked_candidates(
    lists: &[RankedCandidateList],
    rank_constant: u32,
) -> Vec<FusedCandidate> {
    let mut fused = BTreeMap::<String, FusedCandidate>::new();
    for list in lists {
        let mut seen = BTreeSet::new();
        let mut rank = 0usize;
        for record_id in &list.record_ids {
            if !seen.insert(record_id.as_str()) {
                continue;
            }
            rank += 1;
            let entry = fused
                .entry(record_id.clone())
                .or_insert_with(|| FusedCandidate {
                    record_id: record_id.clone(),
                    contributions: Vec::new(),
                    score: 0.0,
                });
            if let Some(existing) = entry.contributions.iter_mut().find(|contribution| {
                contribution.query_index == list.query_index && contribution.route == list.route
            }) {
                existing.rank = existing.rank.min(rank);
                continue;
            }
            entry.contributions.push(RankContribution {
                query_index: list.query_index,
                route: list.route,
                rank,
            });
        }
    }
    let mut ranked = fused.into_values().collect::<Vec<_>>();
    for candidate in &mut ranked {
        candidate.score = candidate
            .contributions
            .iter()
            .map(|contribution| 1.0 / (f64::from(rank_constant) + contribution.rank as f64))
            .sum();
    }
    ranked.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.record_id.cmp(&right.record_id))
    });
    ranked
}

/// Fills one scope's candidate budget with candidates it may actually return.
///
/// An unrestricted scope is already exact, so its top-k is used verbatim. A
/// scope described by an exact source set is not expressible as an index
/// filter, so the index is overfetched in deterministic doubling pages and each
/// page is reduced to its authorized candidates until the budget is filled, the
/// index is exhausted, or the bounded overfetch ceiling is reached. Relevance
/// order is preserved throughout.
pub(crate) fn fill_candidates<Fetch>(
    reader: &CatalogReader,
    scope: &KnowledgeRetrievalScope,
    policy: KnowledgeRetrievalPolicy,
    mut fetch: Fetch,
) -> Result<Vec<String>, KnowledgeRetrievalError>
where
    Fetch: FnMut(usize) -> Result<Vec<String>, KnowledgeRetrievalError>,
{
    let budget = policy.candidate_limit;
    if scope.source_restriction.allowed_source_ids.is_empty()
        && scope.filters.facet_filters.is_empty()
    {
        return fetch(budget);
    }
    let ceiling = budget
        .saturating_mul(MAX_RESTRICTED_OVERFETCH_FACTOR)
        .min(MAX_RESTRICTED_CANDIDATE_PAGE)
        .max(budget);
    let mut page = budget;
    loop {
        let candidates = fetch(page)?;
        let exhausted = candidates.len() < page;
        let mut authorized = Vec::with_capacity(budget.min(candidates.len()));
        for batch in candidates.chunks(AUTHORIZATION_BATCH_SIZE) {
            for (record_id, source_id) in reader.visible_candidate_sources(batch, &scope.filters)? {
                if scope.source_restriction.permits(&source_id) {
                    authorized.push(record_id);
                }
            }
        }
        if authorized.len() >= budget {
            authorized.truncate(budget);
            return Ok(authorized);
        }
        if exhausted || page >= ceiling {
            return Ok(authorized);
        }
        page = page.saturating_mul(2).min(ceiling);
    }
}

/// Maps every candidate identity to the lowest scope index that produced it.
pub(crate) fn scope_owners(lists: &[RankedCandidateList]) -> HashMap<String, usize> {
    let mut owners = HashMap::<String, usize>::new();
    for list in lists {
        for record_id in &list.record_ids {
            owners
                .entry(record_id.clone())
                .and_modify(|owner| *owner = (*owner).min(list.scope_index))
                .or_insert(list.scope_index);
        }
    }
    owners
}

pub(crate) const fn semantic_failure_reason(
    error: &KnowledgeRetrievalError,
) -> RouteFallbackReason {
    match error {
        KnowledgeRetrievalError::Index(_) => RouteFallbackReason::SemanticQueryFailed,
        _ => RouteFallbackReason::QueryEmbeddingFailed,
    }
}

pub(crate) fn validate_request(
    request: &KnowledgeRetrievalRequest,
) -> Result<(), KnowledgeRetrievalError> {
    if !request.policy.valid() {
        return Err(KnowledgeRetrievalError::InvalidPolicy);
    }
    if request.queries.len() > MAX_SOURCE_QUERIES {
        return Err(KnowledgeRetrievalError::TooManyQueries {
            maximum: MAX_SOURCE_QUERIES,
            actual: request.queries.len(),
        });
    }
    if request.queries.is_empty()
        || request
            .queries
            .iter()
            .any(|query| query.text.trim().is_empty() || query.text.len() > MAX_QUERY_BYTES)
    {
        return Err(KnowledgeRetrievalError::EmptyQuery);
    }
    if request.scopes.is_empty() || request.scopes.len() > MAX_RETRIEVAL_SCOPES {
        return Err(KnowledgeRetrievalError::InvalidScopes {
            maximum: MAX_RETRIEVAL_SCOPES,
            actual: request.scopes.len(),
        });
    }
    if request.scopes.iter().any(|scope| {
        let mut combined = request.facet_filters.clone();
        combined.extend(scope.filters.facet_filters.clone());
        crate::facet_filter::facet_sql(
            "r",
            &combined,
            crate::facet_filter::CATALOG_VISIBILITY_FACET_PARAMETER_START,
        )
        .is_err()
    }) {
        return Err(KnowledgeRetrievalError::InvalidFacetFilter);
    }
    for scope in &request.scopes {
        if !scope.source_restriction.bounded() {
            return Err(KnowledgeRetrievalError::UnboundedSourceRestriction {
                maximum: MAX_ALLOWED_SOURCES,
                actual: scope.source_restriction.allowed_source_ids.len(),
            });
        }
    }
    Ok(())
}

pub(crate) fn build_evidence(
    evidence: QueryEvidence,
    duplicates: Option<&BTreeSet<String>>,
    adjacent: bool,
    final_rank: usize,
    request: &KnowledgeRetrievalRequest,
) -> Result<KnowledgeEvidence, KnowledgeRetrievalError> {
    let provenance = serde_json::from_str(&evidence.provenance)
        .map_err(|_| KnowledgeRetrievalError::InvalidProvenance)?;
    let navigation = crate::ingestion::is_pdf_navigation(
        &evidence.media_type,
        &evidence.record_kind,
        &evidence.section_path,
        &evidence.content,
    );
    let (excerpt, content) = if evidence.media_type == "application/pdf" {
        (
            fm_semantic_conversion::clean_pdf_toc_text(&evidence.excerpt).0,
            fm_semantic_conversion::clean_pdf_toc_text(&evidence.content).0,
        )
    } else {
        (evidence.excerpt.clone(), evidence.content.clone())
    };
    let stale = request
        .current_hashes
        .get(&evidence.source_id)
        .is_some_and(|hash| hash != &evidence.content_hash);
    Ok(KnowledgeEvidence {
        record_id: evidence.record_id,
        occurrence_id: evidence.occurrence_id,
        source_id: evidence.source_id,
        duplicate_source_ids: duplicates
            .map(|sources| sources.iter().cloned().collect())
            .unwrap_or_default(),
        document_id: evidence.document_id,
        library_id: evidence.library_id,
        chunk_kind: if navigation {
            "navigation".into()
        } else {
            evidence.record_kind
        },
        excerpt,
        content,
        token_count: evidence.token_count,
        section_path: evidence.section_path,
        provenance,
        media_type: Some(evidence.media_type),
        modified_at_ms: (evidence.modified_at_ms != 0).then_some(evidence.modified_at_ms),
        indexed_content_hash: evidence.content_hash,
        generation: evidence.generation,
        pdf_image_skipped_pages: evidence.pdf_image_skipped_pages,
        source_position: evidence.source_position,
        generated: evidence.generated,
        unavailable: !evidence.available,
        stale,
        adjacent,
        final_rank,
    })
}

pub(crate) fn trace_queries(
    queries: &[KnowledgeQuery],
    lists: &[RankedCandidateList],
) -> Vec<TracedQuery> {
    queries
        .iter()
        .enumerate()
        .map(|(index, query)| {
            let count = |route: KnowledgeRoute| {
                lists
                    .iter()
                    .filter(|list| list.query_index == index && list.route == route)
                    .map(|list| list.record_ids.len())
                    .sum()
            };
            TracedQuery {
                text: query.text.clone(),
                reason: query.reason,
                semantic_candidates: count(KnowledgeRoute::Semantic),
                full_text_candidates: count(KnowledgeRoute::FullText),
            }
        })
        .collect()
}

pub(crate) fn trace_entries(
    evidence: &[KnowledgeEvidence],
    fused: &[FusedCandidate],
) -> Vec<TracedEvidence> {
    let fused = fused
        .iter()
        .map(|candidate| (candidate.record_id.as_str(), candidate))
        .collect::<HashMap<_, _>>();
    evidence
        .iter()
        .map(|item| {
            let candidate = fused.get(item.record_id.as_str());
            TracedEvidence {
                record_id: item.record_id.clone(),
                occurrence_id: item.occurrence_id.clone(),
                source_id: item.source_id.clone(),
                document_id: item.document_id.clone(),
                contributions: candidate
                    .map(|candidate| candidate.contributions.clone())
                    .unwrap_or_default(),
                fused_score: candidate.map_or(0.0, |candidate| candidate.score),
                final_rank: item.final_rank,
                provenance: item.provenance.clone(),
                adjacent: item.adjacent,
                generated: item.generated,
                unavailable: item.unavailable,
                stale: item.stale,
            }
        })
        .collect()
}
