//! Labelling a scope with a vocabulary before, or apart from, reading its themes.

use super::*;

/// Whether an analysis labels the scope first.
pub(crate) enum Labelling<'a> {
    /// Label before reading, reporting progress when asked.
    Now(Option<&'a mut (dyn FnMut(u64, u64) + Send)>),
    /// Read the labels already published; a background job brings them up to date.
    Published,
}

impl CorpusThemeCoordinator {
    /// Makes sure the scope's indexed text is labelled with the vocabulary's current concepts.
    ///
    /// The worker keeps the existing labelling when neither the vocabulary's texts nor the
    /// indexed documents changed, so calling this before every analysis costs one cheap request.
    pub(crate) async fn label(
        &self,
        scope: &CorpusScope,
        vocabulary: &Vocabulary,
        cancellation: &CancellationToken,
        progress: Option<&mut (dyn FnMut(u64, u64) + Send)>,
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        scope.validate().map_err(CorpusThemeError::from)?;
        let label_scope = CorpusScope {
            facet_filters: Vec::new(),
            ..scope.clone()
        };
        let lexical_labels = lexical_labels(vocabulary);
        let concepts = bounded_texts(concept_texts(vocabulary), &lexical_labels);
        validate_concept_texts(&concepts, &lexical_labels)?;
        let config = vocabulary.labelling_config.clone();
        config.validate()?;
        let digest = labelling_digest(vocabulary.id.as_str(), &concepts, &lexical_labels, &config);
        let _turn = tokio::select! {
            turn = self.labelling.lock() => turn,
            () = cancellation.cancelled() => {
                return Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::Cancelled));
            }
        };
        match progress {
            Some(progress) => {
                self.capability
                    .label_vocabulary_with_progress_and_options(
                        label_scope.clone(),
                        vocabulary.id.as_str().to_owned(),
                        digest,
                        concepts,
                        lexical_labels,
                        config,
                        cancellation,
                        progress,
                    )
                    .await
            }
            None => {
                self.capability
                    .label_vocabulary_with_options(
                        label_scope.clone(),
                        vocabulary.id.as_str().to_owned(),
                        digest,
                        concepts,
                        lexical_labels,
                        config,
                        cancellation,
                    )
                    .await
            }
        }
    }
}
