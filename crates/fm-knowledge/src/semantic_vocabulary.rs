//! Device-local SKOS vocabularies and reviewed concept labelling.
#![allow(
    missing_docs,
    reason = "self-describing plan and vocabulary records; behaviour is documented on the owning services"
)]
#![allow(
    dead_code,
    reason = "worker-facing labelling primitives are consumed by injected semantic capabilities"
)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::error::KnowledgeError;
use crate::rejection::{Rejection, reason};
use crate::semantic_library::SemanticLibraryStatus;
use fm_transport_dto::{
    AttachSemanticVocabularyRequestDto, ConceptCandidateDto, ConceptCandidateStatusDto,
    DeleteSemanticVocabularyImpactDto, DeleteSemanticVocabularyRequestDto,
    ReviewConceptCandidateActionDto, ReviewConceptCandidateRequestDto, SemanticVocabularyDto,
    SkosConceptDto, UpdateSemanticVocabularyLabellingRequestDto,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;
use thiserror::Error;

mod analyst;
mod skos;
pub use skos::SkosConcept;

#[cfg(test)]
mod phase_c_tests;

#[cfg(test)]
mod analyst_tests;

#[cfg(test)]
const VALID_VOCABULARY: &str = r#"{
      "format": "procyon-skos-1",
      "id": "research-topics",
      "name": "Research topics",
      "concepts": [
        {
          "uri": "https://example.test/concepts/ai",
          "prefLabels": {"en": "Artificial intelligence", "nl": "Kunstmatige intelligentie"},
          "altLabels": {"en": ["AI"]},
          "definitions": {"en": "Systems performing tasks associated with intelligence."},
          "scopeNotes": {"en": "Use for documents substantially about AI."},
          "broader": [],
          "narrower": ["https://example.test/concepts/ml"],
          "related": [],
          "extensions": {"https://example.test/source": "curated"}
        },
        {
          "uri": "https://example.test/concepts/ml",
          "prefLabels": {"en": "Machine learning"},
          "altLabels": {},
          "definitions": {},
          "scopeNotes": {},
          "broader": ["https://example.test/concepts/ai"],
          "narrower": [],
          "related": [],
          "extensions": {}
        }
      ],
      "extensions": {"https://example.test/license": "CC0"}
    }"#;

const SKOS_FORMAT: &str = "procyon-skos-1";
const MAX_CONCEPTS: usize = 100_000;
const MAX_TEXT_BYTES: usize = 32 * 1024;
const MAX_EXTENSION_BYTES: usize = 256 * 1024;

/// Stable device-local vocabulary identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VocabularyId(String);

impl VocabularyId {
    fn parse(value: String) -> Result<Self, VocabularyError> {
        if value.is_empty()
            || value.len() > 128
            || !value
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "-._".contains(character))
        {
            return Err(VocabularyError::InvalidVocabularyId(value));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Provenance for a review-only candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CandidateProvenance {
    Statistical,
    Embedding,
    Llm {
        profile_id: String,
        model_version: String,
    },
}

/// Review status; only accepted candidates become authoritative concepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CandidateStatus {
    Pending,
    Accepted,
    Rejected,
}

/// One derived concept proposal with bounded local evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptCandidate {
    pub id: String,
    pub label: String,
    pub synonyms: Vec<String>,
    pub supporting_chunk_ids: Vec<String>,
    pub confidence: f32,
    pub corpus_frequency: u64,
    pub provenance: CandidateProvenance,
    pub status: CandidateStatus,
}

impl ConceptCandidate {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        mut synonyms: Vec<String>,
        mut supporting_chunk_ids: Vec<String>,
        confidence: f32,
        corpus_frequency: u64,
        provenance: CandidateProvenance,
    ) -> Result<Self, VocabularyError> {
        let id = id.into();
        let label = label.into();
        validate_short_identifier(&id)?;
        validate_text(&label)?;
        if !(0.0..=1.0).contains(&confidence) || corpus_frequency == 0 {
            return Err(VocabularyError::InvalidCandidate(id));
        }
        synonyms.sort();
        synonyms.dedup();
        supporting_chunk_ids.sort();
        supporting_chunk_ids.dedup();
        if supporting_chunk_ids.is_empty() || supporting_chunk_ids.len() > 32 {
            return Err(VocabularyError::InvalidCandidate(id));
        }
        for value in &synonyms {
            validate_text(value)?;
        }
        for value in &supporting_chunk_ids {
            validate_short_identifier(value)?;
        }
        Ok(Self {
            id,
            label,
            synonyms,
            supporting_chunk_ids,
            confidence,
            corpus_frequency,
            provenance,
            status: CandidateStatus::Pending,
        })
    }
}

/// Explicit review action.
pub enum ReviewDecision {
    Accept,
    AcceptEdited {
        concept_uri: String,
        pref_label: String,
    },
    Reject,
}

/// Authoritative vocabulary plus its durable review queue and attachments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vocabulary {
    pub id: VocabularyId,
    pub name: String,
    pub concepts: BTreeMap<String, SkosConcept>,
    #[serde(default)]
    pub extensions: BTreeMap<String, Value>,
    #[serde(default)]
    pub workspace_ids: BTreeSet<String>,
    #[serde(default)]
    pub root_ids: BTreeSet<String>,
    #[serde(default)]
    pub review_queue: BTreeMap<String, ConceptCandidate>,
    #[serde(default)]
    pub revision: u64,
    /// Per-vocabulary matching parameters, defaulted for older stores.
    #[serde(default, rename = "labelling_config", alias = "labellingConfig")]
    pub labelling_config: fm_semantic_worker::vocabulary_labelling::LabellingConfig,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VocabularyStoreDocument {
    schema_version: u32,
    vocabularies: BTreeMap<String, Vocabulary>,
}

/// Durable authoritative vocabulary/review store. Derived vectors and labels are deliberately
/// absent so ordinary settings backup contains only sources and user decisions.
pub struct VocabularyStore {
    path: PathBuf,
    document: Mutex<VocabularyStoreDocument>,
}

/// Where the semantic vocabularies of this installation are stored.
#[derive(Debug, Clone)]
pub struct VocabularyCatalog {
    path: PathBuf,
}

impl VocabularyCatalog {
    /// Places the vocabulary file inside the settings directory.
    pub fn in_directory(settings_directory: &Path) -> Self {
        Self {
            path: settings_directory.join("semantic-vocabularies.json"),
        }
    }

    /// Opens the vocabulary store, creating it empty when no file exists yet.
    pub fn open(&self) -> Result<VocabularyStore, VocabularyError> {
        VocabularyStore::open(&self.path)
    }

    /// Preferred SKOS labels by concept URI. Labels are cosmetic: an unreadable store leaves
    /// the concept URIs unlabelled instead of failing the caller.
    pub fn concept_labels(&self) -> HashMap<String, String> {
        self.open()
            .and_then(|store| store.list())
            .map(|vocabularies| preferred_labels(&vocabularies))
            .unwrap_or_default()
    }

    /// Attaches a vocabulary to a root or workspace that `status` shows the caller can see.
    pub fn attach(
        &self,
        status: &SemanticLibraryStatus,
        request: AttachSemanticVocabularyRequestDto,
    ) -> Result<SemanticVocabularyDto, KnowledgeError> {
        if request
            .root_id
            .as_ref()
            .is_some_and(|root_id| !status.roots.iter().any(|root| root.id == *root_id))
            || request.workspace_id.as_ref().is_some_and(|workspace_id| {
                !status.roots.iter().any(|root| {
                    root.workspace_references.is_empty()
                        || root
                            .workspace_references
                            .iter()
                            .any(|id| id.to_string() == *workspace_id)
                })
            })
        {
            return Err(KnowledgeError::PermissionDenied);
        }
        self.open()
            .map_err(vocabulary_error)?
            .update(&request.vocabulary_id, |vocabulary| {
                vocabulary.attach(request.workspace_id, request.root_id)
            })
            .map(vocabulary_to_dto)
            .map_err(vocabulary_error)
    }

    /// Validates and persists one vocabulary's advanced labelling configuration.
    pub fn update_labelling_config(
        &self,
        request: UpdateSemanticVocabularyLabellingRequestDto,
    ) -> Result<SemanticVocabularyDto, KnowledgeError> {
        let config = fm_semantic_worker::vocabulary_labelling::LabellingConfig {
            spread_factor: request.labelling_config.spread_factor,
            min_score: request.labelling_config.min_score,
            max_concepts_per_chunk: request.labelling_config.max_concepts_per_chunk,
            lexical_fuzzy_distance: request.labelling_config.lexical_fuzzy_distance,
        };
        config
            .validate()
            .map_err(|_| vocabulary_error(VocabularyError::InvalidLabellingPolicy))?;
        self.open()
            .map_err(vocabulary_error)?
            .update(&request.vocabulary_id, |vocabulary| {
                vocabulary.labelling_config = config;
                vocabulary.revision = vocabulary.revision.saturating_add(1);
                Ok(())
            })
            .map(vocabulary_to_dto)
            .map_err(vocabulary_error)
    }

    /// Applies an explicit accept/edit/reject decision to a review-only candidate.
    pub fn review_candidate(
        &self,
        request: ReviewConceptCandidateRequestDto,
    ) -> Result<SemanticVocabularyDto, KnowledgeError> {
        let decision = match request.action {
            ReviewConceptCandidateActionDto::Accept => ReviewDecision::Accept,
            ReviewConceptCandidateActionDto::Reject => ReviewDecision::Reject,
            ReviewConceptCandidateActionDto::Edit => ReviewDecision::AcceptEdited {
                concept_uri: request.concept_uri.ok_or_else(|| {
                    KnowledgeError::from(Rejection::new(
                        reason::CONCEPT_URI_REQUIRED,
                        "concept URI is required",
                    ))
                })?,
                pref_label: request.preferred_label.ok_or_else(|| {
                    KnowledgeError::from(Rejection::new(
                        reason::PREFERRED_LABEL_REQUIRED,
                        "preferred label is required",
                    ))
                })?,
            },
        };
        self.open()
            .map_err(vocabulary_error)?
            .update(&request.vocabulary_id, |vocabulary| {
                vocabulary.review_candidate(&request.candidate_id, decision)
            })
            .map(vocabulary_to_dto)
            .map_err(vocabulary_error)
    }

    /// Previews a deletion, or performs it once any affected attachment is confirmed.
    pub fn delete(
        &self,
        request: DeleteSemanticVocabularyRequestDto,
    ) -> Result<DeleteSemanticVocabularyImpactDto, KnowledgeError> {
        let store = self.open().map_err(vocabulary_error)?;
        let vocabulary = store
            .get(&request.vocabulary_id)
            .map_err(vocabulary_error)?;
        let requires_confirmation =
            !vocabulary.workspace_ids.is_empty() || !vocabulary.root_ids.is_empty();
        let impact = DeleteSemanticVocabularyImpactDto {
            vocabulary_id: request.vocabulary_id.clone(),
            affected_workspace_ids: vocabulary.workspace_ids.iter().cloned().collect(),
            affected_root_ids: vocabulary.root_ids.iter().cloned().collect(),
            requires_confirmation,
            deleted: request.confirm_affected || !requires_confirmation,
        };
        if impact.deleted {
            store
                .delete(&request.vocabulary_id)
                .map_err(vocabulary_error)?;
        }
        Ok(impact)
    }
}

impl VocabularyStore {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, VocabularyError> {
        let path = path.into();
        let document = match fs::read(&path) {
            Ok(bytes) => {
                let document: VocabularyStoreDocument = serde_json::from_slice(&bytes)
                    .map_err(|error| VocabularyError::Malformed(error.to_string()))?;
                if document.schema_version != 1 {
                    return Err(VocabularyError::UnsupportedStoreVersion(
                        document.schema_version,
                    ));
                }
                document
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => VocabularyStoreDocument {
                schema_version: 1,
                vocabularies: BTreeMap::new(),
            },
            Err(error) => return Err(VocabularyError::Storage(error.to_string())),
        };
        Ok(Self {
            path,
            document: Mutex::new(document),
        })
    }

    pub fn import(&self, source: &str) -> Result<Vocabulary, VocabularyError> {
        let vocabulary = import_skos_json(source)?;
        let mut document = self.lock()?;
        if document.vocabularies.contains_key(vocabulary.id.as_str()) {
            return Err(VocabularyError::DuplicateVocabulary(
                vocabulary.id.as_str().to_owned(),
            ));
        }
        document
            .vocabularies
            .insert(vocabulary.id.as_str().to_owned(), vocabulary.clone());
        self.persist(&document)?;
        Ok(vocabulary)
    }

    pub fn list(&self) -> Result<Vec<Vocabulary>, VocabularyError> {
        Ok(self.lock()?.vocabularies.values().cloned().collect())
    }

    pub fn get(&self, id: &str) -> Result<Vocabulary, VocabularyError> {
        self.lock()?
            .vocabularies
            .get(id)
            .cloned()
            .ok_or_else(|| VocabularyError::UnknownVocabulary(id.to_owned()))
    }

    pub fn update(
        &self,
        id: &str,
        update: impl FnOnce(&mut Vocabulary) -> Result<(), VocabularyError>,
    ) -> Result<Vocabulary, VocabularyError> {
        let mut document = self.lock()?;
        let vocabulary = document
            .vocabularies
            .get_mut(id)
            .ok_or_else(|| VocabularyError::UnknownVocabulary(id.to_owned()))?;
        update(vocabulary)?;
        let updated = vocabulary.clone();
        self.persist(&document)?;
        Ok(updated)
    }

    pub fn delete(&self, id: &str) -> Result<Vocabulary, VocabularyError> {
        let mut document = self.lock()?;
        let removed = document
            .vocabularies
            .remove(id)
            .ok_or_else(|| VocabularyError::UnknownVocabulary(id.to_owned()))?;
        self.persist(&document)?;
        Ok(removed)
    }

    fn lock(&self) -> Result<MutexGuard<'_, VocabularyStoreDocument>, VocabularyError> {
        self.document
            .lock()
            .map_err(|_| VocabularyError::Storage("vocabulary lock poisoned".into()))
    }

    fn persist(&self, document: &VocabularyStoreDocument) -> Result<(), VocabularyError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| VocabularyError::Storage(error.to_string()))?;
        }
        let bytes = serde_json::to_vec_pretty(document)
            .map_err(|error| VocabularyError::Malformed(error.to_string()))?;
        let temporary = temporary_path(&self.path);
        fs::write(&temporary, bytes)
            .map_err(|error| VocabularyError::Storage(error.to_string()))?;
        fs::rename(&temporary, &self.path)
            .map_err(|error| VocabularyError::Storage(error.to_string()))
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    path.with_extension(format!(
        "{}.tmp",
        path.extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("json")
    ))
}

/// One locally extracted label occurrence used to build review-only candidates.
pub struct ExtractedConceptLabel {
    pub chunk_id: String,
    pub label: String,
    pub synonyms: Vec<String>,
}

/// Groups unsorted extracted labels deterministically without publishing them.
pub fn extract_concept_candidates(
    labels: &[ExtractedConceptLabel],
    maximum_candidates: usize,
) -> Result<Vec<ConceptCandidate>, VocabularyError> {
    if maximum_candidates == 0 || maximum_candidates > 1_000 {
        return Err(VocabularyError::InvalidCandidateLimit);
    }
    let mut grouped = BTreeMap::<String, (String, BTreeSet<String>, BTreeSet<String>, u64)>::new();
    for occurrence in labels {
        validate_short_identifier(&occurrence.chunk_id)?;
        validate_text(&occurrence.label)?;
        let key = occurrence.label.trim().to_lowercase();
        let entry = grouped.entry(key).or_insert_with(|| {
            (
                occurrence.label.trim().to_owned(),
                BTreeSet::new(),
                BTreeSet::new(),
                0,
            )
        });
        if occurrence.label.trim() < entry.0.as_str() {
            entry.0 = occurrence.label.trim().to_owned();
        }
        entry.1.insert(occurrence.chunk_id.clone());
        entry.2.extend(occurrence.synonyms.iter().cloned());
        entry.3 = entry.3.saturating_add(1);
    }
    let mut candidates = grouped
        .into_iter()
        .map(|(normalized, (label, chunks, synonyms, frequency))| {
            let digest = sha2::Sha256::digest(normalized.as_bytes());
            ConceptCandidate::new(
                format!("candidate-{}", hex_prefix(&digest, 12)),
                label,
                synonyms.into_iter().collect(),
                chunks.into_iter().take(32).collect(),
                (0.5 + (frequency.min(10) as f32 * 0.04)).min(0.9),
                frequency,
                CandidateProvenance::Statistical,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    candidates.sort_by(|left, right| {
        right
            .corpus_frequency
            .cmp(&left.corpus_frequency)
            .then_with(|| left.label.cmp(&right.label))
            .then_with(|| left.id.cmp(&right.id))
    });
    candidates.truncate(maximum_candidates);
    Ok(candidates)
}

fn hex_prefix(bytes: &[u8], length: usize) -> String {
    bytes
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 0x0f])
        .take(length)
        .map(|nibble| char::from_digit(u32::from(nibble), 16).expect("hex nibble"))
        .collect()
}

impl Vocabulary {
    pub fn attach(
        &mut self,
        workspace_id: Option<String>,
        root_id: Option<String>,
    ) -> Result<(), VocabularyError> {
        if workspace_id.is_none() && root_id.is_none() {
            return Err(VocabularyError::MissingAttachmentScope);
        }
        if let Some(workspace_id) = workspace_id {
            validate_short_identifier(&workspace_id)?;
            self.workspace_ids.insert(workspace_id);
        }
        if let Some(root_id) = root_id {
            validate_short_identifier(&root_id)?;
            self.root_ids.insert(root_id);
        }
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }

    pub fn expanded_concept_uris(
        &self,
        concept_uri: &str,
        include_broader: bool,
        include_narrower: bool,
    ) -> Result<Vec<String>, VocabularyError> {
        if !self.concepts.contains_key(concept_uri) {
            return Err(VocabularyError::UnknownConcept(concept_uri.to_owned()));
        }
        let mut selected = BTreeSet::from([concept_uri.to_owned()]);
        let mut pending = vec![concept_uri.to_owned()];
        while let Some(uri) = pending.pop() {
            let concept = &self.concepts[&uri];
            let related = concept
                .broader
                .iter()
                .filter(|_| include_broader)
                .chain(concept.narrower.iter().filter(|_| include_narrower));
            for next in related {
                if selected.insert(next.clone()) {
                    pending.push(next.clone());
                }
            }
        }
        Ok(selected.into_iter().collect())
    }

    pub fn queue_candidate(&mut self, candidate: ConceptCandidate) -> Result<(), VocabularyError> {
        if self.review_queue.contains_key(&candidate.id) {
            return Err(VocabularyError::DuplicateCandidate(candidate.id));
        }
        self.review_queue.insert(candidate.id.clone(), candidate);
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }

    pub fn review_candidate(
        &mut self,
        candidate_id: &str,
        decision: ReviewDecision,
    ) -> Result<(), VocabularyError> {
        let candidate = self
            .review_queue
            .get_mut(candidate_id)
            .ok_or_else(|| VocabularyError::UnknownCandidate(candidate_id.to_owned()))?;
        if candidate.status != CandidateStatus::Pending {
            return Err(VocabularyError::CandidateAlreadyReviewed(
                candidate_id.to_owned(),
            ));
        }
        match decision {
            ReviewDecision::Reject => candidate.status = CandidateStatus::Rejected,
            ReviewDecision::Accept | ReviewDecision::AcceptEdited { .. } => {
                let (uri, label) = match decision {
                    ReviewDecision::Accept => (
                        format!("urn:procyon:{}", candidate.id),
                        candidate.label.clone(),
                    ),
                    ReviewDecision::AcceptEdited {
                        concept_uri,
                        pref_label,
                    } => (concept_uri, pref_label),
                    ReviewDecision::Reject => unreachable!(),
                };
                validate_uri(&uri)?;
                validate_text(&label)?;
                if self.concepts.contains_key(&uri) {
                    return Err(VocabularyError::DuplicateConcept(uri));
                }
                self.concepts.insert(
                    uri.clone(),
                    SkosConcept {
                        uri,
                        pref_labels: BTreeMap::from([("und".into(), label)]),
                        alt_labels: BTreeMap::from([("und".into(), candidate.synonyms.clone())]),
                        exact_alt_labels: BTreeMap::new(),
                        definitions: BTreeMap::new(),
                        scope_notes: BTreeMap::new(),
                        examples: Vec::new(),
                        hidden_labels: Vec::new(),
                        negative_examples: Vec::new(),
                        broader: BTreeSet::new(),
                        narrower: BTreeSet::new(),
                        related: BTreeSet::new(),
                        extensions: BTreeMap::new(),
                    },
                );
                candidate.status = CandidateStatus::Accepted;
            }
        }
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VocabularyDocument {
    format: String,
    id: String,
    name: String,
    concepts: Vec<SkosConcept>,
    #[serde(default)]
    extensions: BTreeMap<String, Value>,
    #[serde(default, alias = "labelling_config")]
    labelling_config: fm_semantic_worker::vocabulary_labelling::LabellingConfig,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SkosLabellingConfig<'a> {
    spread_factor: &'a f32,
    min_score: &'a f32,
    max_concepts_per_chunk: &'a usize,
    lexical_fuzzy_distance: &'a u8,
}

impl<'a> From<&'a fm_semantic_worker::vocabulary_labelling::LabellingConfig>
    for SkosLabellingConfig<'a>
{
    fn from(config: &'a fm_semantic_worker::vocabulary_labelling::LabellingConfig) -> Self {
        Self {
            spread_factor: &config.spread_factor,
            min_score: &config.min_score,
            max_concepts_per_chunk: &config.max_concepts_per_chunk,
            lexical_fuzzy_distance: &config.lexical_fuzzy_distance,
        }
    }
}

impl Serialize for VocabularyDocument {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct as _;
        let mut state = serializer.serialize_struct("VocabularyDocument", 6)?;
        state.serialize_field("format", &self.format)?;
        state.serialize_field("id", &self.id)?;
        state.serialize_field("name", &self.name)?;
        state.serialize_field("concepts", &self.concepts)?;
        state.serialize_field("extensions", &self.extensions)?;
        state.serialize_field(
            "labellingConfig",
            &SkosLabellingConfig::from(&self.labelling_config),
        )?;
        state.end()
    }
}

/// Imports the documented deterministic JSON representation of Procyon's SKOS subset.
pub fn import_skos_json(source: &str) -> Result<Vocabulary, VocabularyError> {
    if source.len() > 16 * 1024 * 1024 {
        return Err(VocabularyError::DocumentTooLarge);
    }
    let document: VocabularyDocument = serde_json::from_str(source)
        .map_err(|error| VocabularyError::Malformed(error.to_string()))?;
    if document.format != SKOS_FORMAT {
        return Err(VocabularyError::UnsupportedFormat(document.format));
    }
    let id = VocabularyId::parse(document.id)?;
    validate_text(&document.name)?;
    if document.concepts.is_empty() || document.concepts.len() > MAX_CONCEPTS {
        return Err(VocabularyError::InvalidConceptCount);
    }
    validate_extensions(&document.extensions)?;
    document
        .labelling_config
        .validate()
        .map_err(|_| VocabularyError::InvalidLabellingPolicy)?;
    let mut concepts = BTreeMap::new();
    for concept in document.concepts {
        validate_concept(&concept)?;
        let uri = concept.uri.clone();
        if concepts.insert(uri.clone(), concept).is_some() {
            return Err(VocabularyError::DuplicateConcept(uri));
        }
    }
    validate_relationships(&concepts)?;
    Ok(Vocabulary {
        id,
        name: document.name,
        concepts,
        extensions: document.extensions,
        workspace_ids: BTreeSet::new(),
        root_ids: BTreeSet::new(),
        review_queue: BTreeMap::new(),
        revision: 1,
        labelling_config: document.labelling_config,
    })
}

/// Exports stable authoritative content without derived embeddings or annotations.
pub fn export_skos_json(vocabulary: &Vocabulary) -> Result<String, VocabularyError> {
    let document = VocabularyDocument {
        format: SKOS_FORMAT.into(),
        id: vocabulary.id.as_str().to_owned(),
        name: vocabulary.name.clone(),
        concepts: vocabulary.concepts.values().cloned().collect(),
        extensions: vocabulary.extensions.clone(),
        labelling_config: vocabulary.labelling_config.clone(),
    };
    serde_json::to_string_pretty(&document)
        .map_err(|error| VocabularyError::Malformed(error.to_string()))
}

fn validate_concept(concept: &SkosConcept) -> Result<(), VocabularyError> {
    validate_uri(&concept.uri)?;
    if concept.pref_labels.is_empty() {
        return Err(VocabularyError::MissingPreferredLabel(concept.uri.clone()));
    }
    for (language, label) in &concept.pref_labels {
        validate_language(language)?;
        validate_text(label)?;
    }
    for (language, labels) in concept.alt_labels.iter().chain(&concept.exact_alt_labels) {
        validate_language(language)?;
        for label in labels {
            validate_text(label)?;
        }
    }
    for (language, value) in concept.definitions.iter().chain(&concept.scope_notes) {
        validate_language(language)?;
        validate_text(value)?;
    }
    for value in concept.examples.iter().chain(&concept.negative_examples) {
        validate_text(value)?;
    }
    for value in &concept.hidden_labels {
        validate_lexical_label(value)?;
    }
    for labels in concept.exact_alt_labels.values() {
        for label in labels {
            validate_lexical_label(label)?;
        }
    }
    validate_extensions(&concept.extensions)?;
    Ok(())
}

fn validate_relationships(concepts: &BTreeMap<String, SkosConcept>) -> Result<(), VocabularyError> {
    for concept in concepts.values() {
        for target in concept
            .broader
            .iter()
            .chain(&concept.narrower)
            .chain(&concept.related)
        {
            if target == &concept.uri || !concepts.contains_key(target) {
                return Err(VocabularyError::UnknownRelationship {
                    source_uri: concept.uri.clone(),
                    target: target.clone(),
                });
            }
        }
        for narrower in &concept.narrower {
            if !concepts[narrower].broader.contains(&concept.uri) {
                return Err(VocabularyError::AsymmetricHierarchy {
                    broader: concept.uri.clone(),
                    narrower: narrower.clone(),
                });
            }
        }
        for broader in &concept.broader {
            if !concepts[broader].narrower.contains(&concept.uri) {
                return Err(VocabularyError::AsymmetricHierarchy {
                    broader: broader.clone(),
                    narrower: concept.uri.clone(),
                });
            }
        }
    }
    let mut complete = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    for uri in concepts.keys() {
        visit_broader(uri, concepts, &mut visiting, &mut complete)?;
    }
    Ok(())
}

fn visit_broader(
    uri: &str,
    concepts: &BTreeMap<String, SkosConcept>,
    visiting: &mut BTreeSet<String>,
    complete: &mut BTreeSet<String>,
) -> Result<(), VocabularyError> {
    if complete.contains(uri) {
        return Ok(());
    }
    if !visiting.insert(uri.to_owned()) {
        return Err(VocabularyError::HierarchyCycle(uri.to_owned()));
    }
    for broader in &concepts[uri].broader {
        visit_broader(broader, concepts, visiting, complete)?;
    }
    visiting.remove(uri);
    complete.insert(uri.to_owned());
    Ok(())
}

fn validate_uri(value: &str) -> Result<(), VocabularyError> {
    if value.starts_with("urn:") || url::Url::parse(value).is_ok_and(|uri| uri.has_host()) {
        Ok(())
    } else {
        Err(VocabularyError::InvalidConceptUri(value.to_owned()))
    }
}

fn validate_language(value: &str) -> Result<(), VocabularyError> {
    if value == "und"
        || (!value.is_empty()
            && value.len() <= 35
            && value
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-'))
    {
        Ok(())
    } else {
        Err(VocabularyError::InvalidLanguage(value.to_owned()))
    }
}

fn validate_text(value: &str) -> Result<(), VocabularyError> {
    if fm_semantic_worker::vocabulary_labelling::normalized_text_is_empty(value)
        || value.len() > MAX_TEXT_BYTES
        || value.contains('\0')
    {
        Err(VocabularyError::InvalidText)
    } else {
        Ok(())
    }
}

fn validate_lexical_label(value: &str) -> Result<(), VocabularyError> {
    validate_text(value)?;
    if value.len() > fm_semantic_worker::vocabulary_labelling::MAX_LEXICAL_LABEL_BYTES {
        return Err(VocabularyError::InvalidLexicalLabel {
            bytes: value.len(),
            maximum: fm_semantic_worker::vocabulary_labelling::MAX_LEXICAL_LABEL_BYTES,
        });
    }
    Ok(())
}

fn validate_short_identifier(value: &str) -> Result<(), VocabularyError> {
    if value.is_empty() || value.len() > 256 || value.contains(char::is_whitespace) {
        Err(VocabularyError::InvalidCandidate(value.to_owned()))
    } else {
        Ok(())
    }
}

fn validate_extensions(extensions: &BTreeMap<String, Value>) -> Result<(), VocabularyError> {
    for (key, value) in extensions {
        validate_uri(key)?;
        if serde_json::to_vec(value)
            .map_err(|error| VocabularyError::Malformed(error.to_string()))?
            .len()
            > MAX_EXTENSION_BYTES
        {
            return Err(VocabularyError::ExtensionTooLarge(key.clone()));
        }
    }
    Ok(())
}

#[derive(Debug, Error, PartialEq)]
pub enum VocabularyError {
    #[error("vocabulary JSON is malformed: {0}")]
    Malformed(String),
    #[error("unsupported SKOS interchange format `{0}`")]
    UnsupportedFormat(String),
    #[error("vocabulary document exceeds the 16 MiB limit")]
    DocumentTooLarge,
    #[error("vocabulary id `{0}` is invalid")]
    InvalidVocabularyId(String),
    #[error("vocabulary must contain between 1 and {MAX_CONCEPTS} concepts")]
    InvalidConceptCount,
    #[error("concept URI `{0}` is invalid")]
    InvalidConceptUri(String),
    #[error("concept `{0}` occurs more than once")]
    DuplicateConcept(String),
    #[error("concept `{0}` has no preferred label")]
    MissingPreferredLabel(String),
    #[error("language tag `{0}` is invalid")]
    InvalidLanguage(String),
    #[error("label, definition, or scope note is invalid")]
    InvalidText,
    #[error(
        "lexical label is {bytes} bytes; hidden and exact-alt labels must be at most {maximum} bytes"
    )]
    InvalidLexicalLabel { bytes: usize, maximum: usize },
    #[error("relationship from `{source_uri}` points to missing or self concept `{target}`")]
    UnknownRelationship { source_uri: String, target: String },
    #[error("broader/narrower relationship `{broader}` -> `{narrower}` is not reciprocal")]
    AsymmetricHierarchy { broader: String, narrower: String },
    #[error("broader hierarchy contains a cycle at `{0}`")]
    HierarchyCycle(String),
    #[error("extension `{0}` exceeds the 256 KiB per-field limit")]
    ExtensionTooLarge(String),
    #[error("candidate `{0}` is invalid")]
    InvalidCandidate(String),
    #[error("candidate `{0}` already exists")]
    DuplicateCandidate(String),
    #[error("candidate `{0}` does not exist")]
    UnknownCandidate(String),
    #[error("candidate `{0}` was already reviewed")]
    CandidateAlreadyReviewed(String),
    #[error("candidate limit must be between 1 and 1,000")]
    InvalidCandidateLimit,
    #[error("labelling thresholds or candidate limit are invalid")]
    InvalidLabellingPolicy,
    #[error("vocabulary `{0}` is already imported")]
    DuplicateVocabulary(String),
    #[error("vocabulary `{0}` does not exist")]
    UnknownVocabulary(String),
    #[error("unsupported vocabulary store schema version `{0}`")]
    UnsupportedStoreVersion(u32),
    #[error("vocabulary storage failed: {0}")]
    Storage(String),
    #[error("a workspace or enrolled root attachment is required")]
    MissingAttachmentScope,
    #[error("concept `{0}` does not exist")]
    UnknownConcept(String),
}

// --- Conversions (folded from `semantic_vocabulary_mapping`) ---

/// Preferred label per concept URI across vocabularies. English wins, then any language; the first
/// vocabulary naming a URI decides, so the result is deterministic for a given store.
pub fn preferred_labels(vocabularies: &[Vocabulary]) -> HashMap<String, String> {
    let mut labels = HashMap::new();
    for vocabulary in vocabularies {
        for concept in vocabulary.concepts.values() {
            if labels.contains_key(&concept.uri) {
                continue;
            }
            let label = concept
                .pref_labels
                .get("en")
                .or_else(|| concept.pref_labels.values().next());
            if let Some(label) = label.filter(|label| !label.trim().is_empty()) {
                labels.insert(concept.uri.clone(), label.clone());
            }
        }
    }
    labels
}

pub fn vocabulary_to_dto(vocabulary: Vocabulary) -> SemanticVocabularyDto {
    SemanticVocabularyDto {
        id: vocabulary.id.as_str().to_owned(),
        name: vocabulary.name,
        concepts: vocabulary
            .concepts
            .into_values()
            .map(|concept| SkosConceptDto {
                uri: concept.uri,
                pref_labels: concept.pref_labels,
                alt_labels: concept.alt_labels,
                exact_alt_labels: concept.exact_alt_labels,
                definitions: concept.definitions,
                scope_notes: concept.scope_notes,
                examples: concept.examples,
                hidden_labels: concept.hidden_labels,
                negative_examples: concept.negative_examples,
                broader: concept.broader.into_iter().collect(),
                narrower: concept.narrower.into_iter().collect(),
                related: concept.related.into_iter().collect(),
                extensions: concept.extensions,
            })
            .collect(),
        extensions: vocabulary.extensions,
        workspace_ids: vocabulary.workspace_ids.into_iter().collect(),
        root_ids: vocabulary.root_ids.into_iter().collect(),
        review_queue: vocabulary
            .review_queue
            .into_values()
            .map(|candidate| ConceptCandidateDto {
                id: candidate.id,
                label: candidate.label,
                synonyms: candidate.synonyms,
                supporting_chunk_ids: candidate.supporting_chunk_ids,
                confidence: candidate.confidence,
                corpus_frequency: candidate.corpus_frequency,
                status: match candidate.status {
                    CandidateStatus::Pending => ConceptCandidateStatusDto::Pending,
                    CandidateStatus::Accepted => ConceptCandidateStatusDto::Accepted,
                    CandidateStatus::Rejected => ConceptCandidateStatusDto::Rejected,
                },
            })
            .collect(),
        revision: vocabulary.revision,
        labelling_config: fm_transport_dto::LabellingConfigDto {
            spread_factor: vocabulary.labelling_config.spread_factor,
            min_score: vocabulary.labelling_config.min_score,
            max_concepts_per_chunk: vocabulary.labelling_config.max_concepts_per_chunk,
            lexical_fuzzy_distance: vocabulary.labelling_config.lexical_fuzzy_distance,
        },
    }
}

pub fn vocabulary_error(error: VocabularyError) -> KnowledgeError {
    KnowledgeError::InvalidRequest(error.to_string())
}

pub fn library_error(error: crate::semantic_library::SemanticLibraryError) -> KnowledgeError {
    use crate::semantic_library::SemanticLibraryError;
    match error {
        SemanticLibraryError::Unavailable => KnowledgeError::ProviderUnavailable,
        SemanticLibraryError::AuthorityDenied { .. } => KnowledgeError::PermissionDenied,
        SemanticLibraryError::NotFound | SemanticLibraryError::NotEnrolled => {
            KnowledgeError::NotFound
        }
        _ => KnowledgeError::InvalidRequest(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn skos_subset_round_trips_multilingual_labels_and_safe_extensions() {
        let vocabulary = import_skos_json(VALID_VOCABULARY).expect("valid vocabulary");
        assert_eq!(vocabulary.id.as_str(), "research-topics");
        assert_eq!(
            vocabulary.concepts["https://example.test/concepts/ai"].pref_labels["nl"],
            "Kunstmatige intelligentie"
        );

        let exported = export_skos_json(&vocabulary).expect("export");
        let round_trip = import_skos_json(&exported).expect("round trip");
        assert_eq!(round_trip, vocabulary);
        assert_eq!(
            round_trip.extensions["https://example.test/license"],
            serde_json::json!("CC0")
        );
    }

    #[test]
    fn skos_examples_negative_examples_and_hidden_labels_round_trip() {
        let source = VALID_VOCABULARY.replace(
            "\"altLabels\": {\"en\": [\"AI\"]},",
            r#""altLabels": {"en": ["AI"]},
          "example": ["AI systems can make mistakes.", "Another worked example."],
          "hiddenLabel": ["machine intelligence"],
          "procyonNegativeExample": ["A passage about a different subject."],"#,
        );
        let vocabulary = import_skos_json(&source).expect("valid vocabulary");

        let exported = export_skos_json(&vocabulary).expect("export");
        let document: Value = serde_json::from_str(&exported).expect("exported JSON");
        let concept = &document["concepts"][0];
        assert_eq!(
            concept["example"],
            serde_json::json!(["AI systems can make mistakes.", "Another worked example."])
        );
        assert_eq!(
            concept["hiddenLabel"],
            serde_json::json!(["machine intelligence"])
        );
        assert_eq!(
            concept["procyonNegativeExample"],
            serde_json::json!(["A passage about a different subject."])
        );

        let round_trip = import_skos_json(&exported).expect("round trip");
        assert_eq!(round_trip, vocabulary);
    }

    #[test]
    fn exact_alt_labels_and_camel_case_labelling_config_round_trip() {
        let source = VALID_VOCABULARY
            .replace(
                "\"altLabels\": {\"en\": [\"AI\"]},",
                r#""altLabels": {"en": [{"text": "AI", "exact": true}, "machine learning"]},
          "exactAltLabels": {"nl": ["exact verborgen"]},
          "hiddenLabel": ["coded label"],"#,
            )
            .replace(
                "      \"extensions\": {\"https://example.test/license\": \"CC0\"}",
                "      \"labellingConfig\": {\n        \"spreadFactor\": 4.5,\n        \"minScore\": 0.35,\n        \"maxConceptsPerChunk\": 5,\n        \"lexicalFuzzyDistance\": 1\n      },\n      \"extensions\": {\"https://example.test/license\": \"CC0\"}",
            );
        let vocabulary = import_skos_json(&source).expect("valid vocabulary");
        let concept = &vocabulary.concepts["https://example.test/concepts/ai"];
        assert_eq!(concept.alt_labels["en"], vec!["machine learning"]);
        assert_eq!(concept.exact_alt_labels["en"], vec!["AI"]);
        assert_eq!(concept.exact_alt_labels["nl"], vec!["exact verborgen"]);
        assert_eq!(vocabulary.labelling_config.spread_factor, 4.5);
        assert_eq!(vocabulary.labelling_config.min_score, 0.35);
        assert_eq!(vocabulary.labelling_config.max_concepts_per_chunk, 5);
        assert_eq!(vocabulary.labelling_config.lexical_fuzzy_distance, 1);

        let exported = export_skos_json(&vocabulary).expect("export");
        let document: Value = serde_json::from_str(&exported).expect("exported JSON");
        assert_eq!(document["labellingConfig"]["spreadFactor"], 4.5);
        assert!(document.get("labelling_config").is_none());
        assert_eq!(
            document["concepts"][0]["altLabels"]["en"],
            serde_json::json!(["machine learning"])
        );
        assert_eq!(
            document["concepts"][0]["exactAltLabels"]["en"],
            serde_json::json!(["AI"])
        );
        assert_eq!(import_skos_json(&exported).expect("round trip"), vocabulary);
    }

    #[test]
    fn legacy_snake_case_labelling_config_is_accepted() {
        let source = VALID_VOCABULARY.replace(
            "      \"extensions\": {\"https://example.test/license\": \"CC0\"}",
            "      \"labelling_config\": {\n        \"spread_factor\": 3.25,\n        \"min_score\": 0.4,\n        \"max_concepts_per_chunk\": 2,\n        \"lexical_fuzzy_distance\": 2\n      },\n      \"extensions\": {\"https://example.test/license\": \"CC0\"}",
        );
        let vocabulary = import_skos_json(&source).expect("legacy config");
        assert_eq!(vocabulary.labelling_config.spread_factor, 3.25);
        assert_eq!(vocabulary.labelling_config.min_score, 0.4);
        assert_eq!(vocabulary.labelling_config.max_concepts_per_chunk, 2);
        assert_eq!(vocabulary.labelling_config.lexical_fuzzy_distance, 2);
    }

    #[test]
    fn lexical_label_limit_is_actionable_and_matches_the_worker_bound() {
        let too_long = "x".repeat(257);
        let source = VALID_VOCABULARY.replace(
            "\"altLabels\": {\"en\": [\"AI\"]},",
            &format!(
                "\"altLabels\": {{\"en\": [\"AI\"]}},\n          \"hiddenLabel\": [\"{too_long}\"],"
            ),
        );
        assert!(matches!(
            import_skos_json(&source),
            Err(VocabularyError::InvalidLexicalLabel {
                bytes: 257,
                maximum: 256
            })
        ));

        let accepted = "x".repeat(256);
        let source = VALID_VOCABULARY.replace(
            "\"altLabels\": {\"en\": [\"AI\"]},",
            &format!(
                "\"altLabels\": {{\"en\": [\"AI\"]}},\n          \"hiddenLabel\": [\"{accepted}\"],"
            ),
        );
        import_skos_json(&source).expect("the worker's maximum lexical label is accepted");
    }

    #[test]
    fn pinned_starter_excerpts_import_without_attachments() {
        let starters = [
            include_str!(
                "../../../frontend/src/features/settings/skos-starters/agrovoc-sustainable-food.json"
            ),
            include_str!(
                "../../../frontend/src/features/settings/skos-starters/gemet-climate-energy.json"
            ),
            include_str!(
                "../../../frontend/src/features/settings/skos-starters/unesco-natural-sciences.json"
            ),
            include_str!(
                "../../../frontend/src/features/settings/skos-starters/unesco-information-technology.json"
            ),
            include_str!(
                "../../../frontend/src/features/settings/skos-starters/unesco-psychology.json"
            ),
            include_str!(
                "../../../frontend/src/features/settings/skos-starters/unesco-defence.json"
            ),
        ];
        for source in starters {
            let vocabulary = import_skos_json(source).expect("starter must satisfy SKOS subset");
            assert!(!vocabulary.concepts.is_empty());
            assert!(vocabulary.root_ids.is_empty());
            assert!(vocabulary.workspace_ids.is_empty());
            let expected_license = if vocabulary.id.as_str().starts_with("unesco-") {
                "https://creativecommons.org/licenses/by-sa/3.0/igo/"
            } else {
                "https://creativecommons.org/licenses/by/4.0/"
            };
            assert_eq!(
                vocabulary.extensions["https://procyon.app/ns/skos-starter/license"],
                expected_license
            );
            if vocabulary.id.as_str().starts_with("unesco-") {
                assert!(vocabulary.concepts.values().all(|concept| {
                    concept
                        .definitions
                        .get("en")
                        .is_some_and(|definition| !definition.trim().is_empty())
                }));
                assert!(
                    vocabulary.extensions["https://procyon.app/ns/skos-starter/enrichment"]
                        .as_str()
                        .is_some_and(|notice| notice.contains("not authored by UNESCO"))
                );
            }
        }
    }

    #[test]
    fn invalid_identities_missing_links_and_hierarchy_cycles_are_actionable() {
        let duplicate = VALID_VOCABULARY.replace(
            "\"https://example.test/concepts/ml\",\n          \"prefLabels\"",
            "\"https://example.test/concepts/ai\",\n          \"prefLabels\"",
        );
        assert!(matches!(
            import_skos_json(&duplicate),
            Err(VocabularyError::DuplicateConcept(uri)) if uri.ends_with("/ai")
        ));

        let missing = VALID_VOCABULARY.replace(
            "\"https://example.test/concepts/ml\"]",
            "\"https://example.test/concepts/missing\"]",
        );
        assert!(matches!(
            import_skos_json(&missing),
            Err(VocabularyError::UnknownRelationship { .. })
        ));

        let cycle = VALID_VOCABULARY
            .replace(
                "\"broader\": [],",
                "\"broader\": [\"https://example.test/concepts/ml\"],",
            )
            .replace(
                "\"narrower\": [],\n          \"related\"",
                "\"narrower\": [\"https://example.test/concepts/ai\"],\n          \"related\"",
            );
        assert!(matches!(
            import_skos_json(&cycle),
            Err(VocabularyError::HierarchyCycle(_))
        ));
    }

    #[test]
    fn candidates_remain_review_only_until_acceptance_and_decisions_persist() {
        let mut vocabulary = import_skos_json(VALID_VOCABULARY).expect("valid vocabulary");
        let candidate = ConceptCandidate::new(
            "candidate-neural",
            "Neural networks",
            vec!["Deep learning".into()],
            vec!["chunk-2".into(), "chunk-1".into()],
            0.71,
            14,
            CandidateProvenance::Statistical,
        )
        .expect("candidate");
        vocabulary.queue_candidate(candidate).expect("queue");
        assert!(
            !vocabulary
                .concepts
                .contains_key("urn:procyon:candidate-neural")
        );

        vocabulary
            .review_candidate(
                "candidate-neural",
                ReviewDecision::AcceptEdited {
                    concept_uri: "https://example.test/concepts/neural-networks".into(),
                    pref_label: "Neural network".into(),
                },
            )
            .expect("accept");
        assert!(
            vocabulary
                .concepts
                .contains_key("https://example.test/concepts/neural-networks")
        );
        assert_eq!(
            vocabulary.review_queue["candidate-neural"].status,
            CandidateStatus::Accepted
        );
    }

    #[test]
    fn extracted_candidates_are_deterministic_review_only_aggregates() {
        let labels = vec![
            ExtractedConceptLabel {
                chunk_id: "chunk-b".into(),
                label: "Machine Learning".into(),
                synonyms: vec!["ML".into()],
            },
            ExtractedConceptLabel {
                chunk_id: "chunk-a".into(),
                label: "machine learning".into(),
                synonyms: vec!["Statistical learning".into()],
            },
            ExtractedConceptLabel {
                chunk_id: "chunk-c".into(),
                label: "Artificial intelligence".into(),
                synonyms: Vec::new(),
            },
        ];
        let mut reversed = labels
            .iter()
            .map(|label| ExtractedConceptLabel {
                chunk_id: label.chunk_id.clone(),
                label: label.label.clone(),
                synonyms: label.synonyms.clone(),
            })
            .collect::<Vec<_>>();
        reversed.reverse();

        let extracted = extract_concept_candidates(&labels, 10).unwrap();
        assert_eq!(
            extracted,
            extract_concept_candidates(&reversed, 10).unwrap()
        );
        assert_eq!(extracted[0].corpus_frequency, 2);
        assert_eq!(extracted[0].status, CandidateStatus::Pending);
        assert_eq!(
            extracted[0].supporting_chunk_ids,
            vec!["chunk-a", "chunk-b"]
        );
        assert_eq!(
            extracted[0].synonyms,
            vec!["ML".to_owned(), "Statistical learning".to_owned()]
        );
    }

    #[test]
    fn authoritative_store_round_trips_sources_reviews_and_deletion() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("semantic/vocabularies.json");
        let store = VocabularyStore::open(&path).unwrap();
        let imported = store.import(VALID_VOCABULARY).unwrap();
        store
            .update(imported.id.as_str(), |vocabulary| {
                vocabulary.queue_candidate(
                    ConceptCandidate::new(
                        "candidate-1",
                        "Retrieval augmented generation",
                        vec!["RAG".into()],
                        vec!["chunk-1".into()],
                        0.72,
                        4,
                        CandidateProvenance::Statistical,
                    )
                    .unwrap(),
                )
            })
            .unwrap();
        store
            .update(imported.id.as_str(), |vocabulary| {
                vocabulary.review_candidate("candidate-1", ReviewDecision::Reject)
            })
            .unwrap();
        drop(store);

        let reopened = VocabularyStore::open(&path).unwrap();
        let restored = reopened.get(imported.id.as_str()).unwrap();
        assert_eq!(
            restored.review_queue["candidate-1"].status,
            CandidateStatus::Rejected
        );
        assert_eq!(reopened.list().unwrap().len(), 1);
        reopened.delete(imported.id.as_str()).unwrap();
        assert!(matches!(
            reopened.get(imported.id.as_str()),
            Err(VocabularyError::UnknownVocabulary(_))
        ));
    }
    /// The shipped Dutch example for vocabulary-driven themes (task 0456) must stay importable.
    #[test]
    fn the_dutch_example_vocabulary_imports_with_a_consistent_hierarchy() {
        let source = include_str!("../../../docs/examples/subversieve-themas-nl.skos.json");
        let vocabulary = import_skos_json(source).unwrap();
        assert_eq!(vocabulary.id.as_str(), "subversieve-themas-nl");
        assert!(vocabulary.concepts.len() >= 30);
        assert!(
            vocabulary
                .concepts
                .values()
                .all(|concept| concept.pref_labels.contains_key("nl")
                    && concept.definitions.contains_key("nl")),
            "every concept has a Dutch label and definition"
        );
        let tops = vocabulary
            .concepts
            .values()
            .filter(|concept| concept.broader.is_empty())
            .count();
        assert!((6..=12).contains(&tops), "{tops} top concepts");
        // The Dutch label is what the themes view shows.
        let labels = preferred_labels(std::slice::from_ref(&vocabulary));
        assert!(labels.values().any(|label| label == "Complotdenken"));
    }
}
