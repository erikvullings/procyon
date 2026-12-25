use super::*;
use fm_semantic_worker::vocabulary_labelling::{MAX_LABEL_VECTORS, MAX_LABEL_VECTORS_PER_CONCEPT};

/// A vocabulary after examples were applied to one of its concepts.
#[derive(Debug, Clone)]
pub struct AppliedExamples {
    /// The vocabulary as stored.
    pub vocabulary: Vocabulary,
    /// New passages left out because labelling takes no more texts for the concept or vocabulary.
    pub skipped: usize,
}

/// The texts of one concept that labelling takes a vector or lexical entry for.
pub(crate) fn vector_texts(concept: &SkosConcept) -> usize {
    concept.pref_labels.len()
        + concept.definitions.len()
        + concept.alt_labels.values().map(Vec::len).sum::<usize>()
        + concept
            .exact_alt_labels
            .values()
            .map(Vec::len)
            .sum::<usize>()
        + concept.hidden_labels.len()
        + concept.examples.len()
        + concept.negative_examples.len()
}

impl VocabularyCatalog {
    /// Appends verified analyst passages as positive or negative concept examples, in turn, as far
    /// as labelling's limits allow. Reassign decisions never reach this method. The vocabulary
    /// revision changes once when the stored example sets actually change; repeating an application
    /// is idempotent.
    pub fn add_analyst_examples(
        &self,
        vocabulary_id: &str,
        concept_uri: &str,
        positive: Vec<String>,
        negative: Vec<String>,
    ) -> Result<AppliedExamples, VocabularyError> {
        for text in positive.iter().chain(&negative) {
            validate_text(text)?;
        }
        let mut skipped = 0;
        let vocabulary = self.open()?.update(vocabulary_id, |vocabulary| {
            let total = vocabulary
                .concepts
                .values()
                .map(vector_texts)
                .sum::<usize>();
            let concept = vocabulary
                .concepts
                .get_mut(concept_uri)
                .ok_or_else(|| VocabularyError::UnknownConcept(concept_uri.to_owned()))?;
            let before = (concept.examples.clone(), concept.negative_examples.clone());
            let confirmed = positive.iter().cloned().collect::<BTreeSet<_>>();
            // A passage confirmed now or before is no negative example.
            concept
                .negative_examples
                .retain(|text| !confirmed.contains(text) && !concept.examples.contains(text));
            let freed = before.1.len() - concept.negative_examples.len();
            let mut room = MAX_LABEL_VECTORS_PER_CONCEPT
                .saturating_sub(vector_texts(concept))
                .min(MAX_LABEL_VECTORS.saturating_sub(total.saturating_sub(freed)));

            let mut seen = concept.examples.iter().cloned().collect::<BTreeSet<_>>();
            let positive = new_texts(positive, &mut seen);
            seen.extend(concept.negative_examples.iter().cloned());
            let negative = new_texts(negative, &mut seen);
            let (mut positive, mut negative) = (positive.into_iter(), negative.into_iter());
            loop {
                let next = [
                    positive.next().map(|text| (true, text)),
                    negative.next().map(|text| (false, text)),
                ];
                if next.iter().all(Option::is_none) {
                    break;
                }
                for (confirmed, text) in next.into_iter().flatten() {
                    if room == 0 {
                        skipped += 1;
                        continue;
                    }
                    room -= 1;
                    if confirmed {
                        concept.examples.push(text);
                    } else {
                        concept.negative_examples.push(text);
                    }
                }
            }
            if before.0 != concept.examples || before.1 != concept.negative_examples {
                vocabulary.revision = vocabulary.revision.saturating_add(1);
            }
            Ok(())
        })?;
        Ok(AppliedExamples {
            vocabulary,
            skipped,
        })
    }
}

/// `texts` without repeats and without what is in `seen`, which gains them.
fn new_texts(texts: Vec<String>, seen: &mut BTreeSet<String>) -> Vec<String> {
    texts
        .into_iter()
        .filter(|text| seen.insert(text.clone()))
        .collect()
}
