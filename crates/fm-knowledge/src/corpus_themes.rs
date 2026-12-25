//! Host orchestration for corpus themes.
//!
//! The semantic worker clusters indexed chunk embeddings; this module only
//! carries an already-authorized scope to it and projects the result into
//! transport DTOs. Vectors never cross this boundary.
#![allow(
    missing_docs,
    reason = "records and errors moved verbatim from fm-application; documented where they are consumed"
)]

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use fm_semantic_worker::corpus_theme_ipc::{ThemeRequest, ThemeResponse};
use fm_semantic_worker::corpus_theme_storage::CorpusScope;
use fm_semantic_worker::corpus_themes::{
    CorpusThemeConfig, CorpusThemeError, CorpusThemeService, CorpusThemeStatus, CorpusThemes,
    DocumentThemeMixture, NoTheme, Theme, ThemePassage, ThemeSources,
};
use fm_semantic_worker::semantic_storage::{
    AnalystDecision, AnalystDecisionAck, StorageError, VerifiedAnalystText,
};
use fm_semantic_worker::vocabulary_labelling::{
    ConceptLexicalLabel, ConceptVector, ConceptVectorKind, LabellingConfig, LabellingOutcome,
    MAX_CONCEPT_TEXT_BYTES, MAX_LABEL_CONCEPTS, MAX_LABEL_VECTORS, MAX_LABEL_VECTORS_PER_CONCEPT,
    MAX_LEXICAL_LABEL_BYTES, normalized_text_is_empty, unit_vector,
};
use fm_semantic_worker::vocabulary_themes::{
    VocabularyConceptNode, VocabularyThemeConfig, VocabularyThemes,
};
use fm_transport_dto::{
    CorpusThemeDto, CorpusThemeOutcomeDto, CorpusThemeSourcesDto, CorpusThemeStatusDto,
    CorpusThemesDto, CorpusThemesResponseDto, DocumentThemeMixtureDto, NoThemeDto, ThemeConceptDto,
    ThemeKeywordDto, ThemeMapPointDto, ThemeShareDto, VocabularyThemesResponseDto,
};
use tokio_util::sync::CancellationToken;

mod analyst;
mod dto;
mod in_process;
use dto::{passage_to_dto, vocabulary_themes_to_dto};

use crate::error::KnowledgeError;
use crate::rejection::{Rejection, reason};
use crate::semantic_library::{SemanticAccessContext, SemanticLibraryService};
use crate::semantic_vocabulary::Vocabulary;
use fm_transport_dto::{ExportCorpusThemesRequestDto, ExportCorpusThemesResponseDto, RagScopeDto};
use fm_vfs::ProviderRegistry;
use uuid::Uuid;

/// Failure of the host-side theme capability.
#[derive(Debug, thiserror::Error)]
pub enum CorpusThemeCapabilityError {
    /// No semantic worker capability was injected, or an ordinary embedding is unavailable.
    #[error("corpus theme capability is unavailable")]
    Unavailable,
    /// The worker cannot accept the current example-aware multi-vector labelling protocol.
    #[error("example-aware multi-vector corpus theme labelling is unsupported")]
    LabellingUnsupported,
    /// The worker refused or failed the request.
    #[error(transparent)]
    Worker(#[from] CorpusThemeError),
    /// The worker rejected the request as malformed or invalid.
    #[error("invalid corpus theme request: {0}")]
    InvalidRequest(String),
    /// The request did not reach the worker or its answer was refused.
    #[error("corpus theme request failed: {0}")]
    Transport(String),
}

/// Worker-side operations needed by the host.
#[async_trait]
pub trait CorpusThemeCapability: Send + Sync {
    /// Reports the scope's revision and whether themes are meaningful.
    async fn status(
        &self,
        scope: CorpusScope,
    ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError>;

    /// Clusters the scope's chunk embeddings.
    async fn analyze(
        &self,
        scope: CorpusScope,
        config: CorpusThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<CorpusThemes, CorpusThemeCapabilityError>;

    /// Lists the sources contributing to one theme of the analysis `fingerprint`.
    async fn theme_sources(
        &self,
        scope: CorpusScope,
        theme: Option<u32>,
        fingerprint: String,
        limit: usize,
        cancellation: &CancellationToken,
    ) -> Result<ThemeSources, CorpusThemeCapabilityError>;

    /// Groups the scope's chunks by the concepts of a vocabulary (task 0456).
    async fn vocabulary_themes(
        &self,
        _scope: CorpusScope,
        _vocabulary_id: String,
        _hierarchy: Vec<VocabularyConceptNode>,
        _config: VocabularyThemeConfig,
        _cancellation: &CancellationToken,
    ) -> Result<VocabularyThemes, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    /// Labels the scope's chunks with the concepts of a vocabulary (task 0460), so that
    /// [`Self::vocabulary_themes`] has something to count. The capability embeds each concept's
    /// labels, definitions, and examples with the library's own model; ordinary embedding
    /// unavailability answers `Unavailable`, while an old worker answers `LabellingUnsupported`.
    async fn label_vocabulary(
        &self,
        _scope: CorpusScope,
        _vocabulary_id: String,
        _request_digest: String,
        _concepts: Vec<ConceptTexts>,
        _cancellation: &CancellationToken,
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    /// Labels with lexical labels and an explicit matching configuration. Older in-process
    /// capabilities retain the vector-only contract by rejecting new inputs rather than dropping
    /// them; the default forwards only the legacy default-config/no-lexical case.
    #[expect(
        clippy::too_many_arguments,
        reason = "the labelling RPC inputs are one explicit operation"
    )]
    async fn label_vocabulary_with_options(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        lexical_labels: Vec<ConceptLexicalLabel>,
        config: LabellingConfig,
        cancellation: &CancellationToken,
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        config.validate()?;
        if lexical_labels.is_empty() && !config.requires_options() {
            self.label_vocabulary(scope, vocabulary_id, request_digest, concepts, cancellation)
                .await
        } else {
            Err(CorpusThemeCapabilityError::LabellingUnsupported)
        }
    }

    /// Labels with live progress and explicit lexical/config inputs.
    #[expect(
        clippy::too_many_arguments,
        reason = "the labelling RPC inputs and progress callback are one operation"
    )]
    async fn label_vocabulary_with_progress_and_options(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        lexical_labels: Vec<ConceptLexicalLabel>,
        config: LabellingConfig,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        config.validate()?;
        if lexical_labels.is_empty() && !config.requires_options() {
            self.label_vocabulary_with_progress(
                scope,
                vocabulary_id,
                request_digest,
                concepts,
                cancellation,
                progress,
            )
            .await
        } else {
            Err(CorpusThemeCapabilityError::LabellingUnsupported)
        }
    }

    /// Labels with live worker progress. The default preserves the existing
    /// capability contract for in-process fakes and other non-IPC backends.
    async fn label_vocabulary_with_progress(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        let _ = progress;
        self.label_vocabulary(scope, vocabulary_id, request_digest, concepts, cancellation)
            .await
    }

    /// Records one analyst decision on an exact vocabulary passage.
    async fn record_analyst_decision(
        &self,
        _scope: CorpusScope,
        _vocabulary_id: String,
        _decision: AnalystDecision,
    ) -> Result<AnalystDecisionAck, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    /// Reads one bounded page of verified analyst example texts.
    async fn analyst_examples(
        &self,
        _scope: CorpusScope,
        _vocabulary_id: String,
        _concept_uri: String,
        _offset: usize,
        _limit: usize,
    ) -> Result<Vec<VerifiedAnalystText>, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }
}

/// One concept text and the kind of evidence it represents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConceptText {
    /// Source kind of this text.
    pub kind: ConceptVectorKind,
    /// Text to embed.
    pub text: String,
}

/// The words that describe one concept: what its embeddings are made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConceptTexts {
    /// Concept identity.
    pub uri: String,
    /// Labels and definitions, each embedded on its own without averaging.
    pub texts: Vec<ConceptText>,
}

/// Applies the worker's combined vector+lexical bounds before any text is embedded or FTS starts.
fn validate_concept_texts(
    concepts: &[ConceptTexts],
    lexical_labels: &[ConceptLexicalLabel],
) -> Result<(), CorpusThemeError> {
    let total = concepts
        .iter()
        .map(|concept| concept.texts.len())
        .fold(0_usize, usize::saturating_add)
        .saturating_add(lexical_labels.len());
    if (concepts.is_empty() && lexical_labels.is_empty()) || total > MAX_LABEL_VECTORS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }
    let mut counts = HashMap::<&str, usize>::new();
    for concept in concepts {
        if concept.uri.is_empty()
            || concept
                .texts
                .iter()
                .any(|text| text.text.len() > MAX_CONCEPT_TEXT_BYTES)
        {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        let count = counts.entry(concept.uri.as_str()).or_default();
        *count = count.saturating_add(concept.texts.len());
        if *count > MAX_LABEL_VECTORS_PER_CONCEPT {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
    }
    for label in lexical_labels {
        if label.uri.is_empty()
            || label.text.len() > MAX_LEXICAL_LABEL_BYTES
            || label.text.contains('\0')
            || normalized_text_is_empty(&label.text)
        {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        let count = counts.entry(label.uri.as_str()).or_default();
        *count = count.saturating_add(1);
        if *count > MAX_LABEL_VECTORS_PER_CONCEPT {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
    }
    if counts.len() > MAX_LABEL_CONCEPTS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }
    Ok(())
}

/// Inert capability used until a host configures a semantic worker.
pub struct UnavailableCorpusThemeCapability;

#[async_trait]
impl CorpusThemeCapability for UnavailableCorpusThemeCapability {
    async fn status(
        &self,
        _scope: CorpusScope,
    ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    async fn analyze(
        &self,
        _scope: CorpusScope,
        _config: CorpusThemeConfig,
        _cancellation: &CancellationToken,
    ) -> Result<CorpusThemes, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    async fn theme_sources(
        &self,
        _scope: CorpusScope,
        _theme: Option<u32>,
        _fingerprint: String,
        _limit: usize,
        _cancellation: &CancellationToken,
    ) -> Result<ThemeSources, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }
}

/// Corpus themes over the host-provided semantic capability, so desktop and
/// server hosts reach the same worker route as indexing and knowledge search.
pub struct SemanticCorpusThemeCapability {
    semantic: crate::semantic::SemanticService,
}

impl SemanticCorpusThemeCapability {
    pub const fn new(semantic: crate::semantic::SemanticService) -> Self {
        Self { semantic }
    }

    async fn call(
        &self,
        request: ThemeRequest,
        cancellation: Option<&CancellationToken>,
    ) -> Result<ThemeResponse, CorpusThemeCapabilityError> {
        self.call_inner(request, cancellation, None).await
    }

    async fn call_with_progress(
        &self,
        request: ThemeRequest,
        cancellation: Option<&CancellationToken>,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<ThemeResponse, CorpusThemeCapabilityError> {
        self.call_inner(request, cancellation, Some(progress)).await
    }

    async fn call_inner(
        &self,
        request: ThemeRequest,
        cancellation: Option<&CancellationToken>,
        progress: Option<&mut (dyn FnMut(u64, u64) + Send)>,
    ) -> Result<ThemeResponse, CorpusThemeCapabilityError> {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(CorpusThemeError::Cancelled.into());
        }
        let request_id =
            crate::semantic::SemanticOperationId::new(uuid::Uuid::new_v4().to_string());
        let execution_request_id = request_id.clone();
        let execution = async move {
            match progress {
                Some(progress) => {
                    self.semantic
                        .corpus_themes_with_progress(
                            execution_request_id.clone(),
                            request,
                            progress,
                        )
                        .await
                }
                None => {
                    self.semantic
                        .corpus_themes(execution_request_id, request)
                        .await
                }
            }
        };
        let outcome = match cancellation {
            Some(token) => tokio::select! {
                result = execution => result,
                () = token.cancelled() => {
                    let _ = self.semantic.cancel(request_id).await;
                    return Err(CorpusThemeError::Cancelled.into());
                }
            },
            None => execution.await,
        };
        match outcome {
            Ok(ThemeResponse::Failure(failure)) => Err(failure.into_error().into()),
            Ok(response) => Ok(response),
            Err(crate::semantic::SemanticError::Cancelled) => {
                Err(CorpusThemeError::Cancelled.into())
            }
            Err(crate::semantic::SemanticError::InvalidRequest(message)) => {
                Err(CorpusThemeCapabilityError::InvalidRequest(message))
            }
            Err(crate::semantic::SemanticError::Unavailable) => {
                Err(CorpusThemeCapabilityError::Unavailable)
            }
            Err(error) => {
                tracing::error!(%error, "corpus theme request failed");
                Err(CorpusThemeCapabilityError::Transport(error.to_string()))
            }
        }
    }
}

#[async_trait]
impl CorpusThemeCapability for SemanticCorpusThemeCapability {
    async fn status(
        &self,
        scope: CorpusScope,
    ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError> {
        match self.call(ThemeRequest::Status { scope }, None).await? {
            ThemeResponse::Status(status) => Ok(status),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn analyze(
        &self,
        scope: CorpusScope,
        config: CorpusThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<CorpusThemes, CorpusThemeCapabilityError> {
        match self
            .call(ThemeRequest::Analyze { scope, config }, Some(cancellation))
            .await?
        {
            ThemeResponse::Themes(themes) => Ok(*themes),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn theme_sources(
        &self,
        scope: CorpusScope,
        theme: Option<u32>,
        fingerprint: String,
        limit: usize,
        cancellation: &CancellationToken,
    ) -> Result<ThemeSources, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::Sources {
                    scope,
                    theme,
                    fingerprint,
                    limit,
                },
                Some(cancellation),
            )
            .await?
        {
            ThemeResponse::Sources(sources) => Ok(sources),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn vocabulary_themes(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        config: VocabularyThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<VocabularyThemes, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::Concepts {
                    scope,
                    vocabulary_id,
                    hierarchy,
                    config,
                },
                Some(cancellation),
            )
            .await?
        {
            ThemeResponse::Concepts(themes) => Ok(*themes),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn label_vocabulary(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        cancellation: &CancellationToken,
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        self.label_vocabulary_with_progress(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            cancellation,
            &mut |_, _| {},
        )
        .await
    }

    async fn label_vocabulary_with_progress(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        self.label_vocabulary_request(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            Vec::new(),
            LabellingConfig::default(),
            cancellation,
            progress,
        )
        .await
    }

    async fn label_vocabulary_with_options(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        lexical_labels: Vec<ConceptLexicalLabel>,
        config: LabellingConfig,
        cancellation: &CancellationToken,
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        self.label_vocabulary_request(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            lexical_labels,
            config,
            cancellation,
            &mut |_, _| {},
        )
        .await
    }

    async fn label_vocabulary_with_progress_and_options(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        lexical_labels: Vec<ConceptLexicalLabel>,
        config: LabellingConfig,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        self.label_vocabulary_request(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            lexical_labels,
            config,
            cancellation,
            progress,
        )
        .await
    }
    async fn record_analyst_decision(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        decision: AnalystDecision,
    ) -> Result<AnalystDecisionAck, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::RecordAnalystDecision {
                    scope,
                    vocabulary_id,
                    decision,
                },
                None,
            )
            .await?
        {
            ThemeResponse::AnalystDecision(ack) => Ok(ack),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    async fn analyst_examples(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        concept_uri: String,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<VerifiedAnalystText>, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::AnalystExamples {
                    scope,
                    vocabulary_id,
                    concept_uri,
                    offset,
                    limit,
                },
                None,
            )
            .await?
        {
            ThemeResponse::AnalystExamples(texts) => Ok(texts),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }
}

/// Most texts the worker embeds per call.
const EMBED_BATCH: usize = 32;
/// Longest text sent to the embedder, in characters. The same bounded string is retained as
/// `ConceptVector.text`, so evidence never exceeds the catalog's 32 KiB storage bound.
const MAX_CONCEPT_TEXT_CHARS: usize = 1_000;

fn bounded_concept_text(text: &str) -> String {
    text.chars().take(MAX_CONCEPT_TEXT_CHARS).collect()
}

/// Largest labelling request the worker's message budget takes, with room for the envelope.
const MAX_LABEL_REQUEST_BYTES: usize = 900 * 1024;
/// Conservative estimated bytes one `f32` takes in a labelling request, at its longest.
const JSON_BYTES_PER_FLOAT: usize = 12;

fn embedding_error(error: crate::semantic::SemanticError) -> CorpusThemeCapabilityError {
    match error {
        crate::semantic::SemanticError::InvalidRequest(message) => {
            CorpusThemeCapabilityError::InvalidRequest(message)
        }
        crate::semantic::SemanticError::Unavailable => CorpusThemeCapabilityError::Unavailable,
        crate::semantic::SemanticError::Cancelled => CorpusThemeError::Cancelled.into(),
        other => CorpusThemeCapabilityError::Transport(other.to_string()),
    }
}

impl SemanticCorpusThemeCapability {
    #[expect(
        clippy::too_many_arguments,
        reason = "the labelling RPC inputs and progress callback are one operation"
    )]
    async fn label_vocabulary_request(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        request_digest: String,
        concepts: Vec<ConceptTexts>,
        lexical_labels: Vec<ConceptLexicalLabel>,
        config: LabellingConfig,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
        scope.validate().map_err(CorpusThemeError::from)?;
        config.validate()?;
        validate_concept_texts(&concepts, &lexical_labels)?;
        let has_vector_inputs = concepts.iter().any(|concept| !concept.texts.is_empty());
        if has_vector_inputs
            && !self
                .semantic
                .supports_multi_vector_labelling()
                .await
                .map_err(embedding_error)?
        {
            return Err(CorpusThemeCapabilityError::LabellingUnsupported);
        }
        if (!lexical_labels.is_empty() || config.requires_options())
            && !self
                .semantic
                .supports_lexical_labelling()
                .await
                .map_err(embedding_error)?
        {
            return Err(CorpusThemeCapabilityError::LabellingUnsupported);
        }
        let vectors = if !has_vector_inputs {
            Vec::new()
        } else {
            let model = self
                .semantic
                .text_embedding_model()
                .await
                .map_err(embedding_error)?;
            self.embed_concepts(&model, &concepts, cancellation).await?
        };
        let estimated_request_bytes = vectors
            .iter()
            .fold(0_usize, |total, vector| {
                total
                    .saturating_add(vector.uri.len())
                    .saturating_add(vector.text.len())
                    .saturating_add(vector.vector.len().saturating_mul(JSON_BYTES_PER_FLOAT))
            })
            .saturating_add(lexical_labels.iter().fold(0_usize, |total, label| {
                total
                    .saturating_add(label.uri.len())
                    .saturating_add(label.text.len())
            }));
        if estimated_request_bytes > MAX_LABEL_REQUEST_BYTES {
            return Err(CorpusThemeError::InvalidConfiguration.into());
        }
        match self
            .call_with_progress(
                ThemeRequest::LabelConcepts {
                    scope,
                    vocabulary_id,
                    request_digest,
                    concepts: vectors,
                    lexical_labels,
                    config,
                },
                Some(cancellation),
                progress,
            )
            .await?
        {
            ThemeResponse::Labelled(outcome) => Ok(outcome),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }

    /// One unit vector per concept text, preserving its source kind and text.
    async fn embed_concepts(
        &self,
        model: &str,
        concepts: &[ConceptTexts],
        cancellation: &CancellationToken,
    ) -> Result<Vec<ConceptVector>, CorpusThemeCapabilityError> {
        let entries = concepts
            .iter()
            .flat_map(|concept| concept.texts.iter().map(move |text| (concept, text)))
            .collect::<Vec<_>>();
        let texts = entries
            .iter()
            .map(|(_, text)| bounded_concept_text(&text.text))
            .collect::<Vec<_>>();
        let mut embedded = Vec::with_capacity(entries.len());
        for (start, batch) in (0..).step_by(EMBED_BATCH).zip(texts.chunks(EMBED_BATCH)) {
            if cancellation.is_cancelled() {
                return Err(CorpusThemeError::Cancelled.into());
            }
            let vectors = self
                .semantic
                .embed_text(batch, true, model)
                .await
                .map_err(embedding_error)?;
            if vectors.len() != batch.len() {
                return Err(CorpusThemeError::InvalidEmbeddings.into());
            }
            for (offset, vector) in vectors.into_iter().enumerate() {
                let (concept, source) = entries[start + offset];
                let Some(vector) = unit_vector(&vector) else {
                    return Err(CorpusThemeError::InvalidEmbeddings.into());
                };
                embedded.push(ConceptVector {
                    uri: concept.uri.clone(),
                    kind: source.kind,
                    // Use the exact bounded representation sent to the embedder for evidence.
                    text: texts[start + offset].clone(),
                    vector,
                });
            }
        }
        let dimensions = embedded
            .first()
            .map(|vector| vector.vector.len())
            .unwrap_or(0);
        if embedded
            .iter()
            .any(|vector| vector.vector.len() != dimensions)
        {
            return Err(CorpusThemeError::InvalidEmbeddings.into());
        }
        let estimated_request_bytes = embedded.iter().fold(0_usize, |total, vector| {
            total
                .saturating_add(vector.uri.len())
                .saturating_add(vector.text.len())
                .saturating_add(vector.vector.len().saturating_mul(JSON_BYTES_PER_FLOAT))
        });
        if estimated_request_bytes > MAX_LABEL_REQUEST_BYTES {
            return Err(CorpusThemeError::InvalidConfiguration.into());
        }
        Ok(embedded)
    }
}

/// Version of how concept texts are built and matched; part of the labelling digest.
const LABELLING_VERSION: &str = "concept-labelling/5";

/// The texts one concept is recognised by: labels, definitions, and positive or negative examples.
/// Hidden and exact-alt labels stay separate for lexical matching and are never embedded.
fn concept_texts(vocabulary: &Vocabulary) -> Vec<ConceptTexts> {
    vocabulary
        .concepts
        .values()
        .map(|concept| {
            let mut texts: Vec<ConceptText> = Vec::new();
            for label in concept.pref_labels.values() {
                texts.push(ConceptText {
                    kind: ConceptVectorKind::PrefLabel,
                    text: label.clone(),
                });
            }
            for (language, definition) in &concept.definitions {
                let text = concept.pref_labels.get(language).map_or_else(
                    || definition.clone(),
                    |label| format!("{label}: {definition}"),
                );
                texts.push(ConceptText {
                    kind: ConceptVectorKind::Definition,
                    text,
                });
            }
            texts.extend(
                concept
                    .alt_labels
                    .values()
                    .flatten()
                    .map(|text| ConceptText {
                        kind: ConceptVectorKind::AltLabel,
                        text: text.clone(),
                    }),
            );
            texts.extend(concept.examples.iter().cloned().map(|text| ConceptText {
                kind: ConceptVectorKind::Example,
                text,
            }));
            texts.extend(
                concept
                    .negative_examples
                    .iter()
                    .cloned()
                    .map(|text| ConceptText {
                        kind: ConceptVectorKind::NegativeExample,
                        text,
                    }),
            );
            for entry in &mut texts {
                entry.text = bounded_concept_text(&entry.text);
            }
            texts.retain(|entry| !entry.text.trim().is_empty());
            texts.sort_by(|left, right| {
                left.text
                    .cmp(&right.text)
                    .then_with(|| (left.kind as u8).cmp(&(right.kind as u8)))
            });
            texts.dedup();
            ConceptTexts {
                uri: concept.uri.clone(),
                texts,
            }
        })
        .filter(|concept| !concept.texts.is_empty())
        .collect()
}

fn lexical_labels(vocabulary: &Vocabulary) -> Vec<ConceptLexicalLabel> {
    vocabulary
        .concepts
        .values()
        .flat_map(|concept| {
            concept
                .hidden_labels
                .iter()
                .chain(concept.exact_alt_labels.values().flatten())
                .map(|text| ConceptLexicalLabel {
                    uri: concept.uri.clone(),
                    text: text.clone(),
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Digest of the host-derived concept inputs and non-threshold matching configuration.
///
/// Spread factor is deliberately excluded so actual runs at different thresholds share request
/// provenance. The worker includes it in its separate matching identity before reusing a generation.
fn labelling_digest(
    vocabulary_id: &str,
    concepts: &[ConceptTexts],
    lexical_labels: &[ConceptLexicalLabel],
    config: &LabellingConfig,
) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let mut digest = Sha256::new();
    digest.update(LABELLING_VERSION.as_bytes());
    digest.update([0]);
    digest.update(vocabulary_id.as_bytes());
    for concept in concepts {
        digest.update([0]);
        digest.update(concept.uri.as_bytes());
        for text in &concept.texts {
            digest.update([1]);
            digest.update([text.kind as u8]);
            digest.update(text.text.as_bytes());
            digest.update([0]);
        }
    }
    for label in lexical_labels {
        digest.update([2]);
        digest.update(label.uri.as_bytes());
        digest.update([0]);
        digest.update(label.text.as_bytes());
        digest.update([0]);
    }
    digest.update(config.min_score.to_le_bytes());
    digest.update((config.max_concepts_per_chunk as u64).to_le_bytes());
    digest
        .finalize()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// Largest number of sources handed to a theme-filtered search.
const THEME_SEARCH_SOURCE_LIMIT: usize = 1_024;

/// Coordinates theme requests over one worker capability.
pub struct CorpusThemeCoordinator {
    capability: Arc<dyn CorpusThemeCapability>,
}

fn validate_scope(scope: &CorpusScope) -> Result<(), KnowledgeError> {
    scope
        .validate()
        .map_err(CorpusThemeError::from)
        .map_err(|error| theme_error_to_application(CorpusThemeCapabilityError::Worker(error)))
}

impl CorpusThemeCoordinator {
    /// Creates a coordinator around an explicit capability.
    #[must_use]
    pub fn new(capability: Arc<dyn CorpusThemeCapability>) -> Self {
        Self { capability }
    }

    /// Current facts about an authorized scope.
    pub async fn status(&self, scope: CorpusScope) -> Result<CorpusThemeStatusDto, KnowledgeError> {
        validate_scope(&scope)?;
        self.capability
            .status(scope)
            .await
            .map(status_to_dto)
            .map_err(theme_error_to_application)
    }

    /// Sources contributing to one theme, to scope a follow-up search.
    pub async fn sources(
        &self,
        scope: CorpusScope,
        theme: Option<u32>,
        fingerprint: String,
        cancellation: &CancellationToken,
    ) -> Result<CorpusThemeSourcesDto, KnowledgeError> {
        validate_scope(&scope)?;
        self.capability
            .theme_sources(
                scope,
                theme,
                fingerprint,
                THEME_SEARCH_SOURCE_LIMIT,
                cancellation,
            )
            .await
            .map(|sources| CorpusThemeSourcesDto {
                source_ids: sources.source_ids,
                truncated: sources.truncated,
            })
            .map_err(theme_error_to_application)
    }

    /// Themes of an authorized scope, or the typed reason there are none.
    pub async fn analyze(
        &self,
        scope: CorpusScope,
        max_themes: Option<u32>,
        titles: &HashMap<String, String>,
        concept_labels: &HashMap<String, String>,
        cancellation: &CancellationToken,
    ) -> Result<CorpusThemesResponseDto, KnowledgeError> {
        validate_scope(&scope)?;
        let mut config = CorpusThemeConfig::default();
        if let Some(max_themes) = max_themes {
            if !(2..=24).contains(&max_themes) {
                return Err(KnowledgeError::InvalidRequest(
                    "maxThemes must be between 2 and 24".to_owned(),
                ));
            }
            config.max_themes = max_themes as usize;
        }
        let model_id = self
            .capability
            .status(scope.clone())
            .await
            .map_err(theme_error_to_application)?
            .model_id;
        let without_themes = |outcome| CorpusThemesResponseDto {
            outcome,
            model_id: model_id.clone(),
            themes: None,
        };
        match self.capability.analyze(scope, config, cancellation).await {
            Ok(themes) => Ok(CorpusThemesResponseDto {
                outcome: CorpusThemeOutcomeDto::Ready,
                model_id: model_id.clone(),
                themes: Some(themes_to_dto(themes, titles, concept_labels)),
            }),
            Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::ProfileTooWeak {
                ..
            })) => Ok(without_themes(CorpusThemeOutcomeDto::ProfileTooWeak)),
            Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::InsufficientContent {
                ..
            })) => Ok(without_themes(CorpusThemeOutcomeDto::InsufficientContent)),
            Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::EmptyScope)) => {
                Ok(without_themes(CorpusThemeOutcomeDto::NoContent))
            }
            Err(error) => Err(theme_error_to_application(error)),
        }
    }

    /// Groups an authorized scope by the concepts of `vocabulary` (task 0456).
    pub async fn analyze_vocabulary(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        min_confidence: Option<f32>,
        titles: &HashMap<String, String>,
        cancellation: &CancellationToken,
    ) -> Result<VocabularyThemesResponseDto, KnowledgeError> {
        self.analyze_vocabulary_inner(
            scope,
            vocabulary,
            min_confidence,
            titles,
            cancellation,
            None,
        )
        .await
    }

    /// Groups an authorized scope while forwarding live labelling progress to
    /// the host caller.
    pub async fn analyze_vocabulary_with_progress(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        min_confidence: Option<f32>,
        titles: &HashMap<String, String>,
        cancellation: &CancellationToken,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<VocabularyThemesResponseDto, KnowledgeError> {
        self.analyze_vocabulary_inner(
            scope,
            vocabulary,
            min_confidence,
            titles,
            cancellation,
            Some(progress),
        )
        .await
    }

    async fn analyze_vocabulary_inner(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        min_confidence: Option<f32>,
        titles: &HashMap<String, String>,
        cancellation: &CancellationToken,
        progress: Option<&mut (dyn FnMut(u64, u64) + Send)>,
    ) -> Result<VocabularyThemesResponseDto, KnowledgeError> {
        validate_scope(&scope)?;
        let mut config = VocabularyThemeConfig::default();
        if let Some(min_confidence) = min_confidence {
            if !(0.0..=1.0).contains(&min_confidence) {
                return Err(KnowledgeError::InvalidRequest(
                    "minConfidence must be between 0 and 1".to_owned(),
                ));
            }
            config.min_confidence = min_confidence;
        }
        // Labelling deliberately uses an unfiltered scope for global concept labels, and the
        // semantic capability embeds concepts before it sends LabelConcepts. Preflight the
        // original filtered scope first so an old worker cannot perform that work and only then
        // reject the subsequent filtered vocabulary request during capability negotiation.
        if !scope.facet_filters.is_empty() {
            self.capability
                .status(scope.clone())
                .await
                .map_err(theme_error_to_application)?;
        }
        let hierarchy = vocabulary
            .concepts
            .values()
            .map(|concept| VocabularyConceptNode {
                uri: concept.uri.clone(),
                broader: concept
                    .broader
                    .iter()
                    .filter(|parent| vocabulary.concepts.contains_key(*parent))
                    .cloned()
                    .collect(),
            })
            .collect::<Vec<_>>();
        let labelling_unavailable = match self
            .label_vocabulary_inner(&scope, vocabulary, cancellation, progress)
            .await
        {
            Ok(()) => false,
            Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::EmptyScope)) => {
                return Ok(VocabularyThemesResponseDto {
                    outcome: CorpusThemeOutcomeDto::NoContent,
                    themes: None,
                });
            }
            // Ordinary embedding unavailability retains the 0460 "not labelled" fallback.
            Err(CorpusThemeCapabilityError::Unavailable) => true,
            // An old worker cannot verify that an active generation belongs to this vocabulary
            // digest. Do not present its legacy annotations as a current multi-vector analysis.
            Err(error @ CorpusThemeCapabilityError::LabellingUnsupported) => {
                return Err(theme_error_to_application(error));
            }
            Err(error) => return Err(theme_error_to_application(error)),
        };
        match self
            .capability
            .vocabulary_themes(
                scope,
                vocabulary.id.as_str().to_owned(),
                hierarchy,
                config,
                cancellation,
            )
            .await
        {
            Ok(themes) => {
                // Without a successful labelling, an active generation has no verified
                // relationship to this vocabulary digest. Only a genuinely unlabelled
                // analysis may use the ordinary embedding-unavailability fallback.
                if labelling_unavailable && themes.labelled {
                    return Err(KnowledgeError::ProviderUnavailable);
                }
                Ok(VocabularyThemesResponseDto {
                    outcome: CorpusThemeOutcomeDto::Ready,
                    themes: Some(vocabulary_themes_to_dto(themes, vocabulary, titles)),
                })
            }
            Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::EmptyScope)) => {
                Ok(VocabularyThemesResponseDto {
                    outcome: CorpusThemeOutcomeDto::NoContent,
                    themes: None,
                })
            }
            Err(error) => Err(theme_error_to_application(error)),
        }
    }

    /// Makes sure the scope's indexed text is labelled with the vocabulary's current concepts.
    ///
    /// The worker keeps the existing labelling when neither the vocabulary's texts nor the
    /// indexed documents changed, so calling this before every analysis costs one cheap request.
    async fn label_vocabulary_inner(
        &self,
        scope: &CorpusScope,
        vocabulary: &Vocabulary,
        cancellation: &CancellationToken,
        progress: Option<&mut (dyn FnMut(u64, u64) + Send)>,
    ) -> Result<(), CorpusThemeCapabilityError> {
        scope.validate().map_err(CorpusThemeError::from)?;
        let label_scope = CorpusScope {
            facet_filters: Vec::new(),
            ..scope.clone()
        };
        let concepts = concept_texts(vocabulary);
        let lexical_labels = lexical_labels(vocabulary);
        validate_concept_texts(&concepts, &lexical_labels)?;
        let config = vocabulary.labelling_config.clone();
        config.validate()?;
        let digest = labelling_digest(vocabulary.id.as_str(), &concepts, &lexical_labels, &config);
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
        .map(|_| ())
    }

    /// Re-authorizes a visible scope into the exact sources the worker may read.
    ///
    /// An empty authorized set stays empty: it never widens to the whole library.
    pub fn resolve_scope(
        library: &SemanticLibraryService,
        workspace_id: Uuid,
        access: &SemanticAccessContext,
        scope: &RagScopeDto,
    ) -> Result<(CorpusScope, HashMap<String, String>), KnowledgeError> {
        let selection = crate::rag::rag_scope_selection(scope)?;
        let resolved = library
            .resolve_knowledge_scope(access, workspace_id.into(), &selection)
            .map_err(crate::knowledge_service::library_error)?;
        Ok((
            CorpusScope {
                tenant_id: resolved.filters.tenant_id,
                library_id: resolved
                    .filters
                    .library_id
                    .ok_or(KnowledgeError::ProviderUnavailable)?,
                source_ids: resolved.allowed_source_ids.into_iter().collect(),
                facet_filters: Vec::new(),
            },
            resolved.titles,
        ))
    }

    /// Analyzes an authorized scope and writes the rendered themes through the destination's
    /// audited `WRITE` path.
    pub async fn export(
        &self,
        scope: CorpusScope,
        titles: &HashMap<String, String>,
        concept_labels: &HashMap<String, String>,
        request: ExportCorpusThemesRequestDto,
        providers: &ProviderRegistry,
    ) -> Result<ExportCorpusThemesResponseDto, KnowledgeError> {
        let response = self
            .analyze(
                scope,
                None,
                titles,
                concept_labels,
                &CancellationToken::new(),
            )
            .await?;
        let themes = response.themes.ok_or_else(|| {
            KnowledgeError::InvalidRequest(format!(
                "there are no themes to export ({:?})",
                response.outcome
            ))
        })?;
        let rendered = crate::corpus_theme_export::render(
            request.format,
            &themes,
            &request.themes,
            &request.labels,
            &crate::corpus_theme_export::ExportOptions {
                include_passages: request.include_passages,
                include_documents: request.include_documents,
                base_uri: request.base_uri,
                scope_label: request.scope.label.clone(),
                generated_on: chrono::Local::now().format("%Y-%m-%d").to_string(),
            },
        )?;
        let destination: fm_domain::Location = request.destination.into();
        crate::corpus_theme_export::write_export(
            providers,
            &destination,
            request.overwrite,
            &rendered.bytes,
        )
        .await?;
        Ok(ExportCorpusThemesResponseDto {
            location: destination.into(),
            bytes_written: rendered.bytes.len() as u64,
            theme_count: rendered.theme_count,
        })
    }
}

fn status_to_dto(status: CorpusThemeStatus) -> CorpusThemeStatusDto {
    CorpusThemeStatusDto {
        index_revision: status.index_revision,
        document_count: status.document_count,
        chunk_count: status.chunk_count,
        model_id: status.model_id,
        profile_too_weak: status.profile_too_weak,
    }
}

fn theme_failed(detail: impl Into<String>) -> KnowledgeError {
    let detail = detail.into();
    tracing::error!(%detail, "corpus themes failed");
    KnowledgeError::from(
        Rejection::new(
            reason::CORPUS_THEMES_FAILED,
            "the corpus themes could not be computed",
        )
        .with("detail", detail.chars().take(200).collect::<String>()),
    )
}

pub fn theme_error_to_application(error: CorpusThemeCapabilityError) -> KnowledgeError {
    match error {
        CorpusThemeCapabilityError::Unavailable
        | CorpusThemeCapabilityError::LabellingUnsupported => KnowledgeError::ProviderUnavailable,
        CorpusThemeCapabilityError::InvalidRequest(message) => {
            KnowledgeError::InvalidRequest(message)
        }
        CorpusThemeCapabilityError::Transport(detail) => theme_failed(detail),
        CorpusThemeCapabilityError::Worker(error) => match error {
            CorpusThemeError::Cancelled => KnowledgeError::OperationCancelled,
            CorpusThemeError::ProfileMismatch => KnowledgeError::from(Rejection::new(
                reason::CORPUS_THEME_PROFILE_MISMATCH,
                "the indexed vectors belong to a different embedding model; rebuild the index",
            )),
            CorpusThemeError::IndexNotBuilt => KnowledgeError::from(Rejection::new(
                reason::CORPUS_THEME_INDEX_NOT_BUILT,
                "the semantic index is empty or still being built",
            )),
            CorpusThemeError::ThemesStale => KnowledgeError::from(Rejection::new(
                reason::CORPUS_THEMES_STALE,
                "the corpus themes are out of date; analyse again",
            )),
            CorpusThemeError::InvalidConfiguration | CorpusThemeError::InvalidFacetFilter => {
                KnowledgeError::InvalidRequest(error.to_string())
            }
            CorpusThemeError::Storage(
                fm_semantic_worker::semantic_storage::StorageError::InvalidFacetFilter(_),
            ) => KnowledgeError::InvalidRequest("invalid facet filter".into()),
            CorpusThemeError::Storage(storage)
                if matches!(
                    storage,
                    StorageError::InvalidAnalystDecision
                        | StorageError::AnalystDecisionSourceNotFound
                        | StorageError::AnalystDecisionContentMismatch
                ) =>
            {
                KnowledgeError::InvalidRequest(storage.to_string())
            }
            CorpusThemeError::ProfileTooWeak { .. }
            | CorpusThemeError::EmptyScope
            | CorpusThemeError::InsufficientContent { .. } => KnowledgeError::Internal,
            CorpusThemeError::Remote
            | CorpusThemeError::InvalidEmbeddings
            | CorpusThemeError::CorruptRun
            | CorpusThemeError::Storage(_) => theme_failed(error.to_string()),
        },
    }
}

fn themes_to_dto(
    themes: CorpusThemes,
    titles: &HashMap<String, String>,
    concept_labels: &HashMap<String, String>,
) -> CorpusThemesDto {
    let title = |source_id: &str| titles.get(source_id).cloned().unwrap_or_default();
    CorpusThemesDto {
        index_revision: themes.index_revision,
        fingerprint: themes.fingerprint,
        algorithm_version: themes.algorithm_version,
        model_id: themes.model_tag,
        chunk_count: themes.chunk_count,
        document_count: themes.document_count,
        sampled: themes.sampled,
        incremental: themes.incremental,
        themes: themes
            .themes
            .into_iter()
            .map(|theme| theme_to_dto(theme, &title, concept_labels))
            .collect(),
        no_theme: no_theme_to_dto(themes.no_theme, &title),
        document_mixtures: themes
            .document_mixtures
            .into_iter()
            .map(|mixture| mixture_to_dto(mixture, &title))
            .collect(),
        mixtures_truncated: themes.mixtures_truncated,
        map_points: themes
            .map_points
            .into_iter()
            .map(|point| ThemeMapPointDto {
                x: point.x,
                y: point.y,
                theme: point.theme,
                passage: passage_to_dto(point.passage, &title),
            })
            .collect(),
        map_sampled: themes.map_sampled,
        response_truncated: themes.response_truncated,
        map_points_truncated: themes.map_points_truncated,
    }
}

fn theme_to_dto(
    theme: Theme,
    title: &impl Fn(&str) -> String,
    concept_labels: &HashMap<String, String>,
) -> CorpusThemeDto {
    CorpusThemeDto {
        id: theme.id,
        chunk_count: theme.chunk_count,
        document_count: theme.document_count,
        share: theme.share,
        keywords: theme
            .keywords
            .into_iter()
            .map(|keyword| ThemeKeywordDto {
                term: keyword.term,
                score: keyword.score,
            })
            .collect(),
        passages: theme
            .passages
            .into_iter()
            .map(|passage| passage_to_dto(passage, title))
            .collect(),
        concepts: theme
            .concepts
            .into_iter()
            .map(|concept| ThemeConceptDto {
                label: concept_labels.get(&concept.concept_id).cloned(),
                concept_id: concept.concept_id,
                chunk_count: concept.chunk_count,
            })
            .collect(),
    }
}

fn no_theme_to_dto(no_theme: NoTheme, title: &impl Fn(&str) -> String) -> NoThemeDto {
    NoThemeDto {
        chunk_count: no_theme.chunk_count,
        document_count: no_theme.document_count,
        share: no_theme.share,
        passages: no_theme
            .passages
            .into_iter()
            .map(|passage| passage_to_dto(passage, title))
            .collect(),
    }
}

fn mixture_to_dto(
    mixture: DocumentThemeMixture,
    title: &impl Fn(&str) -> String,
) -> DocumentThemeMixtureDto {
    DocumentThemeMixtureDto {
        title: title(&mixture.source_id),
        source_id: mixture.source_id,
        chunk_count: mixture.chunk_count,
        shares: mixture
            .shares
            .into_iter()
            .map(|share| ThemeShareDto {
                theme: share.theme,
                chunk_count: share.chunk_count,
                share: share.share,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests;
