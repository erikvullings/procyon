//! "Find similar files" (task 0306): a file's own text is the query of an ordinary semantic search,
//! so consent, exclusions and the embedding profile are those of any other search.

use std::collections::HashSet;

use fm_semantic_conversion::{ConversionOutcome, StructuralUnit};
use uuid::Uuid;

/// Characters of the seed file that are embedded; a local model reads little more than this.
const QUERY_CHARS: usize = 2_000;

/// How far below the best hit a file's best passage may score and still be listed. The owner chose
/// a cut-off relative to the best hit; the width is not measured per embedding model.
const MAX_SCORE_DROP: f32 = 0.05;

/// The hits, given as `(entry, score of its best passage)`, too far below the best one to list.
pub(crate) fn far_from_best(hits: impl Iterator<Item = (Uuid, f32)> + Clone) -> HashSet<Uuid> {
    let Some(best) = hits.clone().map(|(_, score)| score).max_by(f32::total_cmp) else {
        return HashSet::new();
    };
    hits.filter(|(_, score)| *score < best - MAX_SCORE_DROP)
        .map(|(entry, _)| entry)
        .collect()
}

/// The start of the document's text, or `None` when it holds none.
pub(crate) fn similarity_query(outcome: &ConversionOutcome) -> Option<String> {
    match outcome {
        ConversionOutcome::Converted(document) => excerpt(document.units()),
        _ => None,
    }
}

fn excerpt(units: &[StructuralUnit]) -> Option<String> {
    let text: String = units
        .iter()
        .flat_map(|unit| unit.text.split_whitespace().chain(["\n"]))
        .flat_map(|word| word.chars().chain([' ']))
        .take(QUERY_CHARS)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::service_tests::{location_dto_for, service};

    async fn query_of(name: &str, content: &str) -> Option<String> {
        let (dir, service) = service();
        let path = dir.path().join(name);
        std::fs::write(&path, content).expect("write");
        let outcome = service
            .convert_document_for_semantics(location_dto_for(&path).into(), Default::default())
            .await
            .expect("convert");
        similarity_query(&outcome)
    }

    #[test]
    fn only_hits_close_to_the_best_one_are_listed() {
        let [best, close, far] = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
        let hits = [(close, 0.87), (best, 0.91), (far, 0.80)];

        assert_eq!(far_from_best(hits.into_iter()), HashSet::from([far]));
        assert!(far_from_best(std::iter::empty()).is_empty());
    }

    #[tokio::test]
    async fn the_query_is_the_start_of_the_files_own_text() {
        let text = format!("harbour cranes {}", "lorem ".repeat(1_000));
        let query = query_of("report.txt", &text).await.expect("text");

        assert!(query.starts_with("harbour cranes lorem"), "{query}");
        assert!(query.chars().count() <= QUERY_CHARS);
    }

    #[tokio::test]
    async fn a_file_without_text_gives_no_query() {
        assert_eq!(query_of("blank.txt", "  \n\n").await, None);
        assert_eq!(query_of("data.bin", "\0\u{1}\u{2}").await, None);
    }
}
