//! Discovered themes a vocabulary does not cover (task 0486): per theme, the passages no concept
//! matched.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{
    CorpusThemeError, CorpusThemeService, ThemePassage, keep_nearest, passage_of,
};

/// Unmatched passages shown per theme.
const PASSAGES: usize = 5;
/// Sources shown per theme.
const SOURCES: usize = 5;
/// Characters per excerpt, so that every theme's passages fit one reply.
const EXCERPT_CHARS: usize = 1_500;

/// A source and how many of a theme's unmatched passages it holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GapSource {
    /// Authorized source.
    pub source_id: String,
    /// Unmatched passages in it.
    pub passages: u64,
}

/// One theme seen from a vocabulary.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ThemeGap {
    /// Theme id in the analysis.
    pub theme: u32,
    /// Passages of the theme.
    pub chunk_count: u64,
    /// Passages without any concept of the vocabulary.
    pub unmatched_count: u64,
    /// Unmatched passages nearest the theme's centre.
    pub passages: Vec<ThemePassage>,
    /// Sources with the most unmatched passages.
    pub sources: Vec<GapSource>,
}

#[derive(Default)]
struct Tally {
    chunks: u64,
    unmatched: u64,
    passages: Vec<ThemePassage>,
    sources: BTreeMap<String, u64>,
}

impl CorpusThemeService {
    /// The themes of the analysis named by `fingerprint`, most unmatched passages first.
    ///
    /// # Errors
    /// [`CorpusThemeError::ThemesStale`] when the analysis no longer describes the index, plus
    /// cancellation and storage failures.
    pub fn theme_gaps(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        fingerprint: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<ThemeGap>, CorpusThemeError> {
        let run = self.current_run(scope, fingerprint)?;
        let matched = self
            .catalog
            .active_concept_annotations(&scope.tenant_id, &scope.library_id, vocabulary_id)?
            .into_iter()
            .map(|annotation| annotation.record_id)
            .collect::<HashSet<_>>();
        let mut tallies = BTreeMap::<u32, Tally>::new();
        let mut failure = None;
        let mut seen = 0_u64;
        self.catalog.visit_corpus_chunks(scope, |chunk| {
            seen += 1;
            if seen.is_multiple_of(256) && cancellation.is_cancelled() {
                failure = Some(CorpusThemeError::Cancelled);
                return false;
            }
            if chunk.vector.len() != self.identity().dimensions {
                failure = Some(CorpusThemeError::InvalidEmbeddings);
                return false;
            }
            let Some((theme, distance)) = run.model.placement(&chunk.vector) else {
                return true;
            };
            let tally = tallies.entry(theme).or_default();
            tally.chunks += 1;
            if !matched.contains(&chunk.chunk_id) {
                tally.unmatched += 1;
                *tally.sources.entry(chunk.source_id.clone()).or_default() += 1;
                let mut passage = passage_of(&chunk, distance);
                if let Some((end, _)) = passage.excerpt.char_indices().nth(EXCERPT_CHARS) {
                    passage.excerpt.truncate(end);
                }
                keep_nearest(&mut tally.passages, passage, PASSAGES);
            }
            true
        })?;
        if let Some(error) = failure {
            return Err(error);
        }
        let mut gaps = tallies
            .into_iter()
            .map(|(theme, tally)| {
                let mut sources = tally
                    .sources
                    .into_iter()
                    .map(|(source_id, passages)| GapSource {
                        source_id,
                        passages,
                    })
                    .collect::<Vec<_>>();
                sources.sort_by(|left, right| {
                    right
                        .passages
                        .cmp(&left.passages)
                        .then_with(|| left.source_id.cmp(&right.source_id))
                });
                sources.truncate(SOURCES);
                ThemeGap {
                    theme,
                    chunk_count: tally.chunks,
                    unmatched_count: tally.unmatched,
                    passages: tally.passages,
                    sources,
                }
            })
            .collect::<Vec<_>>();
        // Share unmatched times size is the number of unmatched passages.
        gaps.sort_by(|left, right| {
            right
                .unmatched_count
                .cmp(&left.unmatched_count)
                .then_with(|| left.theme.cmp(&right.theme))
        });
        Ok(gaps)
    }
}
