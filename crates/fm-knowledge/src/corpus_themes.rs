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
use fm_semantic_worker::vocabulary_themes::{
    VocabularyConceptNode, VocabularyThemeConfig, VocabularyThemes,
};
use fm_transport_dto::{
    CorpusThemeDto, CorpusThemeOutcomeDto, CorpusThemeSourcesDto, CorpusThemeStatusDto,
    CorpusThemesDto, CorpusThemesResponseDto, DocumentThemeMixtureDto, NoThemeDto, ThemeConceptDto,
    ThemeKeywordDto, ThemeMapPointDto, ThemePassageDto, ThemeShareDto, VocabularyConceptPassageDto,
    VocabularyConceptThemeDto, VocabularyThemesDto, VocabularyThemesResponseDto,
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
}
