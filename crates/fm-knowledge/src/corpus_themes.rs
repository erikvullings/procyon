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
use fm_semantic_worker::vocabulary_analysis::{
    BucketGranularity, ConceptAnalysis, ConceptAnalysisConfig,
};
use fm_semantic_worker::vocabulary_labelling::{
    ConceptVector, LabellingConfig, LabellingOutcome, MAX_LABEL_CONCEPTS,
};
use fm_semantic_worker::vocabulary_themes::{
    VocabularyConceptNode, VocabularyThemeConfig, VocabularyThemes,
};
use fm_transport_dto::corpus_themes::{
    AnalyzeConceptAnalysisRequestDto, ConceptAnalysisCooccurrenceEdgeDto, ConceptAnalysisDto,
    ConceptAnalysisEmergingDto, ConceptAnalysisGranularityDto, ConceptAnalysisPassageDto,
    ConceptAnalysisResponseDto, ConceptAnalysisSourceCellDto, ConceptAnalysisSourceMatrixDto,
    ConceptAnalysisTimelinePointDto, ConceptAnalysisTimelineSeriesDto,
};
use fm_transport_dto::{
    CorpusThemeDto, CorpusThemeOutcomeDto, CorpusThemeSourcesDto, CorpusThemeStatusDto,
    CorpusThemesDto, CorpusThemesResponseDto, DocumentThemeMixtureDto, NoThemeDto, ThemeConceptDto,
    ThemeKeywordDto, ThemeMapPointDto, ThemePassageDto, ThemeShareDto, VocabularyConceptPassageDto,
    VocabularyConceptThemeDto, VocabularyMapPointDto, VocabularyThemesDto,
    VocabularyThemesResponseDto,
};
use tokio_util::sync::CancellationToken;

use crate::error::KnowledgeError;
use crate::rejection::{Rejection, reason};
use crate::semantic_library::{SemanticAccessContext, SemanticLibraryService};
use crate::semantic_vocabulary::{SkosConcept, Vocabulary};
use fm_transport_dto::{ExportCorpusThemesRequestDto, ExportCorpusThemesResponseDto, RagScopeDto};
use fm_vfs::ProviderRegistry;
use uuid::Uuid;

/// Failure of the host-side theme capability.
#[derive(Debug, thiserror::Error)]
pub enum CorpusThemeCapabilityError {
    /// No semantic worker capability was injected.
    #[error("corpus theme capability is unavailable")]
    Unavailable,
    /// The worker refused or failed the request.
    #[error(transparent)]
    Worker(#[from] CorpusThemeError),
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

    /// Aggregates the scope's vocabulary annotations by date, source and concept pair (task 0481).
    async fn concept_analysis(
        &self,
        _scope: CorpusScope,
        _vocabulary_id: String,
        _hierarchy: Vec<VocabularyConceptNode>,
        _config: ConceptAnalysisConfig,
        _cancellation: &CancellationToken,
    ) -> Result<ConceptAnalysis, CorpusThemeCapabilityError> {
        Err(CorpusThemeCapabilityError::Unavailable)
    }

    /// Labels the scope's chunks with the concepts of a vocabulary (task 0460), so that
    /// [`Self::vocabulary_themes`] has something to count. The capability embeds each concept's
    /// texts with the library's own model; a capability that cannot embed answers `Unavailable`.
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
}

/// The words that describe one concept: what its embedding is made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConceptTexts {
    /// Concept identity.
    pub uri: String,
    /// Labels, and labels with the definition, each embedded on its own and averaged.
    pub texts: Vec<String>,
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

#[async_trait]
impl CorpusThemeCapability for CorpusThemeService {
    async fn status(
        &self,
        scope: CorpusScope,
    ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError> {
        let service = self.clone();
        tokio::task::spawn_blocking(move || service.status(&scope))
            .await
            .map_err(|_| CorpusThemeError::Cancelled)?
            .map_err(CorpusThemeCapabilityError::from)
    }

    async fn analyze(
        &self,
        scope: CorpusScope,
        config: CorpusThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<CorpusThemes, CorpusThemeCapabilityError> {
        let service = self.clone();
        // Dropping this future (a disconnected client) cancels the CPU-bound work.
        let token = cancellation.child_token();
        let _guard = token.clone().drop_guard();
        tokio::task::spawn_blocking(move || service.analyze(&scope, &config, &token))
            .await
            .map_err(|_| CorpusThemeError::Cancelled)?
            .map_err(CorpusThemeCapabilityError::from)
    }

    async fn theme_sources(
        &self,
        scope: CorpusScope,
        theme: Option<u32>,
        fingerprint: String,
        limit: usize,
        cancellation: &CancellationToken,
    ) -> Result<ThemeSources, CorpusThemeCapabilityError> {
        let service = self.clone();
        let token = cancellation.child_token();
        let _guard = token.clone().drop_guard();
        tokio::task::spawn_blocking(move || {
            service.theme_sources(&scope, theme, &fingerprint, limit, &token)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn vocabulary_themes(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        config: VocabularyThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<VocabularyThemes, CorpusThemeCapabilityError> {
        let service = self.clone();
        let token = cancellation.child_token();
        let _guard = token.clone().drop_guard();
        tokio::task::spawn_blocking(move || {
            service.analyze_vocabulary(&scope, &vocabulary_id, &hierarchy, &config, &token)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
    }

    async fn concept_analysis(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        config: ConceptAnalysisConfig,
        cancellation: &CancellationToken,
    ) -> Result<ConceptAnalysis, CorpusThemeCapabilityError> {
        let service = self.clone();
        let token = cancellation.clone();
        let _guard = token.clone().drop_guard();
        tokio::task::spawn_blocking(move || {
            service.analyze_concept_analysis(&scope, &vocabulary_id, &hierarchy, &config, &token)
        })
        .await
        .map_err(|_| CorpusThemeError::Cancelled)?
        .map_err(CorpusThemeCapabilityError::from)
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
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(CorpusThemeError::Cancelled.into());
        }
        let request_id =
            crate::semantic::SemanticOperationId::new(uuid::Uuid::new_v4().to_string());
        let execution = self.semantic.corpus_themes(request_id.clone(), request);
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

    async fn concept_analysis(
        &self,
        scope: CorpusScope,
        vocabulary_id: String,
        hierarchy: Vec<VocabularyConceptNode>,
        config: ConceptAnalysisConfig,
        cancellation: &CancellationToken,
    ) -> Result<ConceptAnalysis, CorpusThemeCapabilityError> {
        match self
            .call(
                ThemeRequest::Analysis {
                    scope,
                    vocabulary_id,
                    hierarchy,
                    config,
                },
                Some(cancellation),
            )
            .await?
        {
            ThemeResponse::Analysis(analysis) => Ok(*analysis),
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
        let model = self
            .semantic
            .text_embedding_model()
            .await
            .map_err(embedding_error)?;
        let vectors = self.embed_concepts(&model, &concepts, cancellation).await?;
        match self
            .call(
                ThemeRequest::LabelConcepts {
                    scope,
                    vocabulary_id,
                    request_digest,
                    concepts: vectors,
                    config: LabellingConfig::default(),
                },
                Some(cancellation),
            )
            .await?
        {
            ThemeResponse::Labelled(outcome) => Ok(outcome),
            _ => Err(CorpusThemeError::Remote.into()),
        }
    }
}

/// Most texts the worker embeds per call.
const EMBED_BATCH: usize = 32;
/// Longest text sent to the embedder, in characters.
const MAX_CONCEPT_TEXT_CHARS: usize = 1_000;
/// Largest labelling request the worker's message budget takes, with room for the envelope.
const MAX_LABEL_REQUEST_BYTES: usize = 900 * 1024;
/// Bytes one `f32` takes in the JSON request, at its longest.
const JSON_BYTES_PER_FLOAT: usize = 12;

fn embedding_error(error: crate::semantic::SemanticError) -> CorpusThemeCapabilityError {
    match error {
        crate::semantic::SemanticError::Unavailable => CorpusThemeCapabilityError::Unavailable,
        crate::semantic::SemanticError::Cancelled => CorpusThemeError::Cancelled.into(),
        other => CorpusThemeCapabilityError::Transport(other.to_string()),
    }
}

impl SemanticCorpusThemeCapability {
    /// One unit vector per concept: the mean of its texts' query embeddings.
    async fn embed_concepts(
        &self,
        model: &str,
        concepts: &[ConceptTexts],
        cancellation: &CancellationToken,
    ) -> Result<Vec<ConceptVector>, CorpusThemeCapabilityError> {
        let owners = concepts
            .iter()
            .enumerate()
            .flat_map(|(index, concept)| std::iter::repeat_n(index, concept.texts.len()))
            .collect::<Vec<_>>();
        let texts = concepts
            .iter()
            .flat_map(|concept| &concept.texts)
            .map(|text| {
                text.chars()
                    .take(MAX_CONCEPT_TEXT_CHARS)
                    .collect::<String>()
            })
            .collect::<Vec<_>>();
        let mut sums: Vec<Vec<f32>> = vec![Vec::new(); concepts.len()];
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
                let sum = &mut sums[owners[start + offset]];
                if sum.is_empty() {
                    *sum = vec![0.0; vector.len()];
                }
                if sum.len() != vector.len() {
                    return Err(CorpusThemeError::InvalidEmbeddings.into());
                }
                for (total, value) in sum.iter_mut().zip(&vector) {
                    *total += value;
                }
            }
        }
        let dimensions = sums.iter().map(Vec::len).max().unwrap_or(0);
        if concepts.len() * dimensions * JSON_BYTES_PER_FLOAT > MAX_LABEL_REQUEST_BYTES {
            return Err(CorpusThemeError::InvalidConfiguration.into());
        }
        concepts
            .iter()
            .zip(sums)
            .map(|(concept, vector)| {
                let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
                if !(norm.is_finite() && norm > 0.0) {
                    return Err(CorpusThemeError::InvalidEmbeddings.into());
                }
                Ok(ConceptVector {
                    uri: concept.uri.clone(),
                    vector: vector.iter().map(|value| value / norm).collect(),
                })
            })
            .collect()
    }
}

/// Version of how concept texts are built and matched; part of the labelling digest.
const LABELLING_VERSION: &str = "concept-labelling/1";

/// The texts one concept is recognised by: each label, and each label with its definition.
fn concept_texts(vocabulary: &Vocabulary) -> Vec<ConceptTexts> {
    vocabulary
        .concepts
        .values()
        .map(|concept| {
            let mut texts: Vec<String> = Vec::new();
            for (language, label) in &concept.pref_labels {
                texts.push(label.clone());
                if let Some(definition) = concept.definitions.get(language) {
                    texts.push(format!("{label}: {definition}"));
                }
            }
            texts.extend(concept.alt_labels.values().flatten().cloned());
            texts.retain(|text| !text.trim().is_empty());
            texts.sort();
            texts.dedup();
            ConceptTexts {
                uri: concept.uri.clone(),
                texts,
            }
        })
        .filter(|concept| !concept.texts.is_empty())
        .collect()
}

/// Digest of everything a labelling is derived from on the host side.
fn labelling_digest(vocabulary_id: &str, concepts: &[ConceptTexts]) -> String {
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
            digest.update(text.as_bytes());
        }
    }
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

impl CorpusThemeCoordinator {
    /// Creates a coordinator around an explicit capability.
    #[must_use]
    pub fn new(capability: Arc<dyn CorpusThemeCapability>) -> Self {
        Self { capability }
    }

    /// Current facts about an authorized scope.
    pub async fn status(&self, scope: CorpusScope) -> Result<CorpusThemeStatusDto, KnowledgeError> {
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
        let mut config = VocabularyThemeConfig::default();
        if let Some(min_confidence) = min_confidence {
            if !(0.0..=1.0).contains(&min_confidence) {
                return Err(KnowledgeError::InvalidRequest(
                    "minConfidence must be between 0 and 1".to_owned(),
                ));
            }
            config.min_confidence = min_confidence;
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
        match self
            .label_vocabulary(&scope, vocabulary, cancellation)
            .await
        {
            Ok(()) => {}
            Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::EmptyScope)) => {
                return Ok(VocabularyThemesResponseDto {
                    outcome: CorpusThemeOutcomeDto::NoContent,
                    themes: None,
                });
            }
            // A capability that cannot embed leaves the analysis to report "not labelled".
            Err(CorpusThemeCapabilityError::Unavailable) => {}
            Err(error) => return Err(theme_error_to_application(error)),
        }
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
            Ok(themes) => Ok(VocabularyThemesResponseDto {
                outcome: CorpusThemeOutcomeDto::Ready,
                themes: Some(vocabulary_themes_to_dto(themes, vocabulary, titles)),
            }),
            Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::EmptyScope)) => {
                Ok(VocabularyThemesResponseDto {
                    outcome: CorpusThemeOutcomeDto::NoContent,
                    themes: None,
                })
            }
            Err(error) => Err(theme_error_to_application(error)),
        }
    }

    /// Aggregates an authorized scope's vocabulary annotations for analysis views (task 0481).
    pub async fn concept_analysis(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        request: &AnalyzeConceptAnalysisRequestDto,
        titles: &HashMap<String, String>,
        cancellation: &CancellationToken,
    ) -> Result<ConceptAnalysisResponseDto, KnowledgeError> {
        let mut config = ConceptAnalysisConfig::default();
        if let Some(min_confidence) = request.min_confidence {
            if !(0.0..=1.0).contains(&min_confidence) {
                return Err(KnowledgeError::InvalidRequest(
                    "minConfidence must be between 0 and 1".to_owned(),
                ));
            }
            config.min_confidence = min_confidence;
        }
        config.date_from_ms = request.date_from_ms;
        config.date_to_ms = request.date_to_ms;
        config.source_ids = request.source_ids.clone();
        config.concepts = request.concepts.clone();
        config.weight_by = request.weight_by.clone();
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
        match self
            .capability
            .concept_analysis(
                scope,
                request.vocabulary_id.clone(),
                hierarchy,
                config,
                cancellation,
            )
            .await
        {
            Ok(analysis) => Ok(ConceptAnalysisResponseDto {
                outcome: CorpusThemeOutcomeDto::Ready,
                analysis: Some(concept_analysis_to_dto(analysis, vocabulary, titles)),
            }),
            Err(CorpusThemeCapabilityError::Worker(CorpusThemeError::EmptyScope)) => {
                Ok(ConceptAnalysisResponseDto {
                    outcome: CorpusThemeOutcomeDto::NoContent,
                    analysis: None,
                })
            }
            Err(error) => Err(theme_error_to_application(error)),
        }
    }

    /// Makes sure the scope's indexed text is labelled with the vocabulary's current concepts.
    ///
    /// The worker keeps the existing labelling when neither the vocabulary's texts nor the
    /// indexed documents changed, so calling this before every analysis costs one cheap request.
    async fn label_vocabulary(
        &self,
        scope: &CorpusScope,
        vocabulary: &Vocabulary,
        cancellation: &CancellationToken,
    ) -> Result<(), CorpusThemeCapabilityError> {
        let concepts = concept_texts(vocabulary);
        if concepts.len() > MAX_LABEL_CONCEPTS {
            return Err(CorpusThemeCapabilityError::Worker(
                CorpusThemeError::InvalidConfiguration,
            ));
        }
        let digest = labelling_digest(vocabulary.id.as_str(), &concepts);
        self.capability
            .label_vocabulary(
                scope.clone(),
                vocabulary.id.as_str().to_owned(),
                digest,
                concepts,
                cancellation,
            )
            .await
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
        CorpusThemeCapabilityError::Unavailable => KnowledgeError::ProviderUnavailable,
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
            CorpusThemeError::InvalidConfiguration => {
                KnowledgeError::InvalidRequest(error.to_string())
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
    }
}

/// Preferred label: Dutch first (the police use case), then English, then any.
fn concept_label(concept: &SkosConcept) -> String {
    concept
        .pref_labels
        .get("nl")
        .or_else(|| concept.pref_labels.get("en"))
        .or_else(|| concept.pref_labels.values().next())
        .cloned()
        .unwrap_or_else(|| concept.uri.clone())
}

fn vocabulary_themes_to_dto(
    themes: VocabularyThemes,
    vocabulary: &Vocabulary,
    titles: &HashMap<String, String>,
) -> VocabularyThemesDto {
    let title = |source_id: &str| titles.get(source_id).cloned().unwrap_or_default();
    VocabularyThemesDto {
        vocabulary_id: themes.vocabulary_id,
        vocabulary_name: vocabulary.name.clone(),
        index_revision: themes.index_revision,
        chunk_count: themes.chunk_count,
        document_count: themes.document_count,
        matched_chunk_count: themes.matched_chunk_count,
        matched_document_count: themes.matched_document_count,
        unmatched_chunk_count: themes.unmatched_chunk_count,
        labelled: themes.labelled,
        concepts: themes
            .concepts
            .into_iter()
            .filter_map(|concept| {
                let definition = vocabulary.concepts.get(&concept.concept_uri)?;
                Some(VocabularyConceptThemeDto {
                    label: concept_label(definition),
                    broader: definition
                        .broader
                        .iter()
                        .filter(|parent| vocabulary.concepts.contains_key(*parent))
                        .cloned()
                        .collect(),
                    concept_uri: concept.concept_uri,
                    chunk_count: concept.chunk_count,
                    document_count: concept.document_count,
                    own_chunk_count: concept.own_chunk_count,
                    own_document_count: concept.own_document_count,
                    share: concept.share,
                    max_confidence: concept.max_confidence,
                    passages: concept
                        .passages
                        .into_iter()
                        .map(|hit| VocabularyConceptPassageDto {
                            confidence: hit.confidence,
                            passage: passage_to_dto(hit.passage, &title),
                        })
                        .collect(),
                    source_ids: concept.source_ids,
                    sources_truncated: concept.sources_truncated,
                })
            })
            .collect(),
        map_points: themes
            .map_points
            .into_iter()
            .map(|point| VocabularyMapPointDto {
                x: point.x,
                y: point.y,
                // A concept this vocabulary no longer defines is shown as unmatched.
                concept_uri: point
                    .concept_uri
                    .filter(|uri| vocabulary.concepts.contains_key(uri)),
                passage: passage_to_dto(point.passage, &title),
            })
            .collect(),
        map_sampled: themes.map_sampled,
    }
}

fn concept_analysis_to_dto(
    analysis: ConceptAnalysis,
    vocabulary: &Vocabulary,
    titles: &HashMap<String, String>,
) -> ConceptAnalysisDto {
    let label = |concept_uri: &str| {
        vocabulary
            .concepts
            .get(concept_uri)
            .map(concept_label)
            .unwrap_or_else(|| concept_uri.to_owned())
    };
    let title = |source_id: &str| titles.get(source_id).cloned().unwrap_or_default();
    let ConceptAnalysis {
        timeline_granularity,
        timeline,
        matrix,
        edges,
        emerging,
        passages,
        numeric_facets,
        matched_chunks,
        matched_documents,
        undated_count,
    } = analysis;
    let sources = matrix.sources;
    let concepts = matrix.concepts;
    let cells = matrix.cells;
    ConceptAnalysisDto {
        timeline_granularity: match timeline_granularity {
            BucketGranularity::Day => ConceptAnalysisGranularityDto::Day,
            BucketGranularity::Week => ConceptAnalysisGranularityDto::Week,
            BucketGranularity::Month => ConceptAnalysisGranularityDto::Month,
        },
        timeline: timeline
            .into_iter()
            .map(|point| ConceptAnalysisTimelinePointDto {
                bucket_start_ms: point.bucket_start_ms,
                series: point
                    .series
                    .into_iter()
                    .map(|series| {
                        let concept_label = label(&series.concept_uri);
                        ConceptAnalysisTimelineSeriesDto {
                            concept_uri: series.concept_uri,
                            label: concept_label,
                            count: series.count,
                            weighted: series.weighted,
                        }
                    })
                    .collect(),
            })
            .collect(),
        matrix: ConceptAnalysisSourceMatrixDto {
            sources,
            concepts,
            cells: cells
                .into_iter()
                .map(|cell| {
                    let source_title = title(&cell.source_id);
                    let concept_label = label(&cell.concept_uri);
                    ConceptAnalysisSourceCellDto {
                        source_id: cell.source_id,
                        title: source_title,
                        concept_uri: cell.concept_uri,
                        label: concept_label,
                        count: cell.count,
                        share: cell.share,
                        weighted: cell.weighted,
                    }
                })
                .collect(),
        },
        edges: edges
            .into_iter()
            .map(|edge| {
                let concept_a_label = label(&edge.concept_a);
                let concept_b_label = label(&edge.concept_b);
                ConceptAnalysisCooccurrenceEdgeDto {
                    concept_a: edge.concept_a,
                    concept_a_label,
                    concept_b: edge.concept_b,
                    concept_b_label,
                    count: edge.count,
                    lift: edge.lift,
                }
            })
            .collect(),
        emerging: emerging
            .into_iter()
            .map(|concept| {
                let concept_label = label(&concept.concept_uri);
                ConceptAnalysisEmergingDto {
                    concept_uri: concept.concept_uri,
                    label: concept_label,
                    latest_bucket_start_ms: concept.latest_bucket_start_ms,
                    latest_count: concept.latest_count,
                    latest_share: concept.latest_share,
                    baseline_share: concept.baseline_share,
                    ratio: concept.ratio,
                }
            })
            .collect(),
        passages: passages
            .into_iter()
            .map(|passage| {
                let concept_label = label(&passage.concept_uri);
                let theme_passage = ThemePassage {
                    chunk_id: passage.chunk_id,
                    document_id: passage.document_id,
                    source_id: passage.source_id,
                    source_position: passage.source_position,
                    section_path: passage.section_path,
                    provenance: passage.provenance,
                    excerpt: passage.excerpt,
                    distance: 0.0,
                };
                ConceptAnalysisPassageDto {
                    concept_uri: passage.concept_uri,
                    label: concept_label,
                    confidence: passage.confidence,
                    passage: passage_to_dto(theme_passage, &title),
                    facet_value: passage.facet_value,
                }
            })
            .collect(),
        numeric_facets,
        matched_chunks,
        matched_documents,
        undated_count,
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

fn passage_to_dto(passage: ThemePassage, title: &impl Fn(&str) -> String) -> ThemePassageDto {
    ThemePassageDto {
        title: title(&passage.source_id),
        chunk_id: passage.chunk_id,
        source_id: passage.source_id,
        source_position: passage.source_position,
        section_path: passage.section_path,
        provenance: passage.provenance,
        excerpt: passage.excerpt,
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
mod tests {
    use fm_semantic_worker::corpus_themes::{MapPoint, ThemeShare};

    use super::*;

    fn passage(source: &str) -> ThemePassage {
        ThemePassage {
            chunk_id: "chunk-1".into(),
            document_id: "document-1".into(),
            source_id: source.into(),
            source_position: 4,
            section_path: vec![],
            provenance: "{\"kind\":\"jsonlRecord\",\"line\":42}".into(),
            excerpt: "text".into(),
            distance: 0.0,
        }
    }

    fn themes() -> CorpusThemes {
        CorpusThemes {
            algorithm_version: "v".into(),
            model_tag: "m".into(),
            index_revision: "rev".into(),
            fingerprint: "fp".into(),
            chunk_count: 1,
            document_count: 1,
            sampled: false,
            fitted_chunks: 1,
            themes: vec![],
            no_theme: NoTheme {
                chunk_count: 1,
                document_count: 1,
                share: 1.0,
                passages: vec![passage("source-a")],
            },
            document_mixtures: vec![DocumentThemeMixture {
                document_id: "document-1".into(),
                source_id: "source-a".into(),
                chunk_count: 1,
                shares: vec![ThemeShare {
                    theme: None,
                    chunk_count: 1,
                    share: 1.0,
                }],
            }],
            mixtures_truncated: false,
            map_points: vec![MapPoint {
                x: 0.5,
                y: -0.5,
                theme: None,
                passage: passage("source-a"),
            }],
            map_sampled: true,
            centroids_recomputed: 0,
            centroids_reused: 0,
            from_cache: false,
            incremental: false,
        }
    }

    #[test]
    fn dto_carries_host_titles_line_provenance_and_no_worker_identities() {
        let titles = HashMap::from([("source-a".to_owned(), "feed.jsonl".to_owned())]);
        let dto = themes_to_dto(themes(), &titles, &HashMap::new());
        assert_eq!(dto.map_points[0].passage.title, "feed.jsonl");
        assert!(dto.map_points[0].passage.provenance.contains("\"line\":42"));
        assert!(dto.map_sampled);
        assert_eq!(dto.document_mixtures[0].title, "feed.jsonl");
        let json = serde_json::to_string(&dto).unwrap();
        assert!(
            !json.contains("document-1"),
            "opaque worker document ids stay internal"
        );
    }

    #[test]
    fn unknown_titles_stay_empty_rather_than_exposing_source_ids_as_names() {
        let dto = themes_to_dto(themes(), &HashMap::new(), &HashMap::new());
        assert_eq!(dto.map_points[0].passage.title, "");
    }

    mod labelling {
        use std::sync::Mutex;

        use super::*;
        use crate::semantic_vocabulary::import_skos_json;

        const VOCABULARY: &str = r#"{
            "format": "procyon-skos-1", "id": "topics", "name": "Topics",
            "concepts": [
              {"uri": "urn:c:1", "prefLabels": {"nl": "Complot"},
               "altLabels": {"nl": ["Samenzwering"]},
               "definitions": {"nl": "Het idee van een geheim plan"}},
              {"uri": "urn:c:2", "prefLabels": {"nl": "Haat"}}
            ]
        }"#;

        #[derive(Default)]
        struct Fake {
            labelled: Mutex<Vec<(String, Vec<ConceptTexts>)>>,
            label_error: Mutex<Option<CorpusThemeCapabilityError>>,
            analysed: Mutex<u32>,
        }

        fn empty_themes() -> VocabularyThemes {
            VocabularyThemes {
                vocabulary_id: "topics".into(),
                index_revision: "rev".into(),
                chunk_count: 0,
                document_count: 0,
                matched_chunk_count: 0,
                matched_document_count: 0,
                unmatched_chunk_count: 0,
                labelled: true,
                concepts: Vec::new(),
                map_points: Vec::new(),
                map_sampled: false,
            }
        }

        #[async_trait]
        impl CorpusThemeCapability for Fake {
            async fn status(
                &self,
                _: CorpusScope,
            ) -> Result<CorpusThemeStatus, CorpusThemeCapabilityError> {
                Err(CorpusThemeCapabilityError::Unavailable)
            }

            async fn analyze(
                &self,
                _: CorpusScope,
                _: CorpusThemeConfig,
                _: &CancellationToken,
            ) -> Result<CorpusThemes, CorpusThemeCapabilityError> {
                Err(CorpusThemeCapabilityError::Unavailable)
            }

            async fn theme_sources(
                &self,
                _: CorpusScope,
                _: Option<u32>,
                _: String,
                _: usize,
                _: &CancellationToken,
            ) -> Result<ThemeSources, CorpusThemeCapabilityError> {
                Err(CorpusThemeCapabilityError::Unavailable)
            }

            async fn vocabulary_themes(
                &self,
                _: CorpusScope,
                _: String,
                _: Vec<VocabularyConceptNode>,
                _: VocabularyThemeConfig,
                _: &CancellationToken,
            ) -> Result<VocabularyThemes, CorpusThemeCapabilityError> {
                *self.analysed.lock().unwrap() += 1;
                Ok(empty_themes())
            }

            async fn label_vocabulary(
                &self,
                _: CorpusScope,
                _: String,
                digest: String,
                concepts: Vec<ConceptTexts>,
                _: &CancellationToken,
            ) -> Result<LabellingOutcome, CorpusThemeCapabilityError> {
                if let Some(error) = self.label_error.lock().unwrap().take() {
                    return Err(error);
                }
                self.labelled.lock().unwrap().push((digest, concepts));
                Ok(LabellingOutcome {
                    generation: 1,
                    unchanged: false,
                    chunks: 0,
                    annotations: 0,
                    matched_concepts: 0,
                })
            }
        }

        fn scope() -> CorpusScope {
            CorpusScope {
                tenant_id: "tenant".into(),
                library_id: "library".into(),
                source_ids: vec!["source".into()],
            }
        }

        async fn analyse(
            fake: &Arc<Fake>,
            vocabulary: &Vocabulary,
        ) -> Result<VocabularyThemesResponseDto, KnowledgeError> {
            CorpusThemeCoordinator::new(fake.clone())
                .analyze_vocabulary(
                    scope(),
                    vocabulary,
                    None,
                    &HashMap::new(),
                    &CancellationToken::new(),
                )
                .await
        }

        #[tokio::test]
        async fn every_analysis_labels_first_with_the_labels_and_definitions_of_the_concepts() {
            let fake = Arc::new(Fake::default());
            let vocabulary = import_skos_json(VOCABULARY).unwrap();
            let response = analyse(&fake, &vocabulary).await.unwrap();
            assert_eq!(response.outcome, CorpusThemeOutcomeDto::Ready);
            assert_eq!(*fake.analysed.lock().unwrap(), 1);
            let labelled = fake.labelled.lock().unwrap();
            let (_, concepts) = &labelled[0];
            assert_eq!(concepts.len(), 2);
            assert_eq!(concepts[0].uri, "urn:c:1");
            assert_eq!(
                concepts[0].texts,
                [
                    "Complot",
                    "Complot: Het idee van een geheim plan",
                    "Samenzwering"
                ]
            );
            assert_eq!(concepts[1].texts, ["Haat"]);
        }

        #[tokio::test]
        async fn the_digest_follows_the_concept_texts_and_nothing_else() {
            let fake = Arc::new(Fake::default());
            let vocabulary = import_skos_json(VOCABULARY).unwrap();
            analyse(&fake, &vocabulary).await.unwrap();
            let mut renumbered = vocabulary.clone();
            renumbered.revision += 5;
            analyse(&fake, &renumbered).await.unwrap();
            let edited = import_skos_json(&VOCABULARY.replace("Haat", "Haatzaaien")).unwrap();
            analyse(&fake, &edited).await.unwrap();
            let labelled = fake.labelled.lock().unwrap();
            assert_eq!(labelled[0].0, labelled[1].0);
            assert_ne!(labelled[0].0, labelled[2].0);
        }

        #[tokio::test]
        async fn a_capability_that_cannot_label_still_reports_the_analysis() {
            let fake = Arc::new(Fake::default());
            *fake.label_error.lock().unwrap() = Some(CorpusThemeCapabilityError::Unavailable);
            let vocabulary = import_skos_json(VOCABULARY).unwrap();
            let response = analyse(&fake, &vocabulary).await.unwrap();
            assert_eq!(response.outcome, CorpusThemeOutcomeDto::Ready);
            assert_eq!(*fake.analysed.lock().unwrap(), 1);
        }

        #[tokio::test]
        async fn an_empty_scope_is_no_content_and_other_failures_stop_before_the_analysis() {
            let fake = Arc::new(Fake::default());
            let vocabulary = import_skos_json(VOCABULARY).unwrap();
            *fake.label_error.lock().unwrap() = Some(CorpusThemeError::EmptyScope.into());
            let response = analyse(&fake, &vocabulary).await.unwrap();
            assert_eq!(response.outcome, CorpusThemeOutcomeDto::NoContent);
            *fake.label_error.lock().unwrap() = Some(CorpusThemeError::Cancelled.into());
            assert!(analyse(&fake, &vocabulary).await.is_err());
            assert_eq!(*fake.analysed.lock().unwrap(), 0);
        }
    }
}
