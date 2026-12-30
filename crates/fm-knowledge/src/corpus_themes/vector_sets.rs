//! Handing a large concept vector set to the worker in message-sized parts (task 0483).

use fm_semantic_worker::concept_vector_sets::{ConceptVectorSet, VectorSetKey};

use super::*;

/// Most concepts, and concept texts, sent inside the labelling request itself.
pub(super) const INLINE_CONCEPTS: usize = 512;
pub(super) const INLINE_TEXTS: usize = 64;

/// Estimated bytes these take in a message.
pub(super) fn request_bytes(vectors: &[ConceptVector], labels: &[ConceptLexicalLabel]) -> usize {
    vectors.iter().map(vector_bytes).sum::<usize>() + labels.iter().map(label_bytes).sum::<usize>()
}

fn vector_bytes(vector: &ConceptVector) -> usize {
    // The text can double when escaped.
    vector.uri.len() + vector.text.len() * 2 + vector.vector.len() * JSON_BYTES_PER_FLOAT
}

fn label_bytes(label: &ConceptLexicalLabel) -> usize {
    label.uri.len() + label.text.len() * 2 + 32
}

/// Splits a set into parts that each fit one message.
pub(super) fn parts_of(
    vectors: Vec<ConceptVector>,
    labels: Vec<ConceptLexicalLabel>,
    budget: usize,
) -> Vec<ConceptVectorSet> {
    let mut parts = vec![ConceptVectorSet::default()];
    let mut used = 0;
    let mut room = |parts: &mut Vec<ConceptVectorSet>, bytes: usize| {
        if used + bytes > budget && used > 0 {
            parts.push(ConceptVectorSet::default());
            used = 0;
        }
        used += bytes;
    };
    for vector in vectors {
        room(&mut parts, vector_bytes(&vector));
        if let Some(part) = parts.last_mut() {
            part.concepts.push(vector);
        }
    }
    for label in labels {
        room(&mut parts, label_bytes(&label));
        if let Some(part) = parts.last_mut() {
            part.lexical_labels.push(label);
        }
    }
    parts
}

impl SemanticCorpusThemeCapability {
    /// Whether the worker holds the set, or `None` for a worker that cannot keep sets.
    pub(super) async fn concept_vectors_stored(
        &self,
        scope: &CorpusScope,
        key: &VectorSetKey,
        cancellation: &CancellationToken,
    ) -> Result<Option<bool>, CorpusThemeCapabilityError> {
        let request = ThemeRequest::ConceptVectorsStored {
            scope: scope.clone(),
            key: key.clone(),
        };
        match self.call(request, Some(cancellation)).await {
            Ok(ThemeResponse::VectorsStored(stored)) => Ok(Some(stored)),
            // An older worker cannot read the request at all.
            Err(CorpusThemeCapabilityError::InvalidRequest(_)) => Ok(None),
            Err(error) => Err(error),
            Ok(_) => Err(CorpusThemeError::Remote.into()),
        }
    }

    pub(super) async fn store_concept_vectors(
        &self,
        scope: &CorpusScope,
        key: &VectorSetKey,
        vectors: Vec<ConceptVector>,
        labels: Vec<ConceptLexicalLabel>,
        cancellation: &CancellationToken,
    ) -> Result<(), CorpusThemeCapabilityError> {
        let sets = parts_of(vectors, labels, MAX_LABEL_REQUEST_BYTES);
        let parts =
            u32::try_from(sets.len()).map_err(|_| CorpusThemeError::InvalidConfiguration)?;
        let mut complete = false;
        for (part, set) in (0..).zip(sets) {
            let request = ThemeRequest::StoreConceptVectors {
                scope: scope.clone(),
                key: key.clone(),
                part,
                parts,
                set,
            };
            match self.call(request, Some(cancellation)).await? {
                ThemeResponse::VectorsStored(stored) => complete = stored,
                _ => return Err(CorpusThemeError::Remote.into()),
            }
        }
        if complete {
            Ok(())
        } else {
            Err(CorpusThemeError::Remote.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_set_is_split_into_parts_that_each_fit_and_lose_nothing() {
        let vectors = (0..50)
            .map(|index| ConceptVector {
                uri: format!("urn:{index}"),
                kind: ConceptVectorKind::PrefLabel,
                text: "label".into(),
                vector: vec![0.5; 100],
            })
            .collect::<Vec<_>>();
        let labels = vec![ConceptLexicalLabel {
            uri: "urn:0".into(),
            text: "exact".into(),
        }];
        let parts = parts_of(vectors.clone(), labels.clone(), 5_000);
        assert!(parts.len() > 1);
        assert!(
            parts
                .iter()
                .all(|part| request_bytes(&part.concepts, &part.lexical_labels) <= 5_000)
        );
        let joined = parts
            .iter()
            .flat_map(|part| part.concepts.clone())
            .collect::<Vec<_>>();
        assert_eq!(joined, vectors);
        assert_eq!(parts.last().map(|part| &part.lexical_labels), Some(&labels));
    }
}
