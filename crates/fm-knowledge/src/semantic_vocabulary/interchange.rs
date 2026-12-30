//! Reading and writing vocabularies, and the rules every one of them must satisfy.

use super::*;

/// Imports the documented deterministic JSON representation of Procyon's SKOS subset.
pub fn import_skos_json(source: &str) -> Result<Vocabulary, VocabularyError> {
    if source.len() > MAX_DOCUMENT_BYTES {
        return Err(VocabularyError::DocumentTooLarge);
    }
    let document: VocabularyDocument = serde_json::from_str(source)
        .map_err(|error| VocabularyError::Malformed(error.to_string()))?;
    if document.format != SKOS_FORMAT {
        return Err(VocabularyError::UnsupportedFormat(document.format));
    }
    let mut concepts = BTreeMap::new();
    for concept in document.concepts {
        let uri = concept.uri.clone();
        if concepts.insert(uri.clone(), concept).is_some() {
            return Err(VocabularyError::DuplicateConcept(uri));
        }
    }
    build_vocabulary(
        VocabularyId::parse(document.id)?,
        document.name,
        concepts,
        document.extensions,
        document.labelling_config,
    )
}

/// A vocabulary from any supported file.
pub fn import_document(source: &str, scheme: Option<&str>) -> Result<Vocabulary, VocabularyError> {
    if rdf::is_procyon_json(source) {
        return import_skos_json(source);
    }
    if source.len() > MAX_DOCUMENT_BYTES {
        return Err(VocabularyError::DocumentTooLarge);
    }
    let imported = rdf::parse(source)?.import(scheme)?;
    build_vocabulary(
        imported.id,
        imported.name,
        imported.concepts,
        imported.extensions,
        Default::default(),
    )
}

/// The concept schemes a standard SKOS file holds, and what it has that Procyon only keeps.
pub fn inspect_document(source: &str) -> Result<SkosDocumentDto, VocabularyError> {
    if rdf::is_procyon_json(source) {
        return Ok(SkosDocumentDto::default());
    }
    if source.len() > MAX_DOCUMENT_BYTES {
        return Err(VocabularyError::DocumentTooLarge);
    }
    let graph = rdf::parse(source)?;
    Ok(SkosDocumentDto {
        schemes: graph
            .schemes()
            .into_iter()
            .map(|scheme| SkosSchemeDto {
                uri: scheme.uri,
                name: scheme.name,
                concepts: u32::try_from(scheme.concepts).unwrap_or(u32::MAX),
            })
            .collect(),
        unknown_predicates: graph.unknown_predicates().into_iter().collect(),
    })
}

/// Validates a vocabulary's parts as a whole.
fn build_vocabulary(
    id: VocabularyId,
    name: String,
    concepts: BTreeMap<String, SkosConcept>,
    extensions: BTreeMap<String, Value>,
    labelling_config: fm_semantic_worker::vocabulary_labelling::LabellingConfig,
) -> Result<Vocabulary, VocabularyError> {
    validate_text(&name)?;
    if concepts.is_empty() || concepts.len() > MAX_CONCEPTS {
        return Err(VocabularyError::InvalidConceptCount);
    }
    validate_extensions(&extensions)?;
    labelling_config
        .validate()
        .map_err(|_| VocabularyError::InvalidLabellingPolicy)?;
    for concept in concepts.values() {
        validate_concept(concept)?;
    }
    validate_relationships(&concepts)?;
    Ok(Vocabulary {
        id,
        name,
        concepts,
        extensions,
        workspace_ids: BTreeSet::new(),
        root_ids: BTreeSet::new(),
        review_queue: BTreeMap::new(),
        revision: 1,
        labelling_config,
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

/// Depth first without recursion: a file may hold a chain of any length.
fn visit_broader<'a>(
    root: &'a str,
    concepts: &'a BTreeMap<String, SkosConcept>,
    visiting: &mut BTreeSet<&'a str>,
    complete: &mut BTreeSet<&'a str>,
) -> Result<(), VocabularyError> {
    let mut stack = vec![(root, false)];
    while let Some((uri, expanded)) = stack.pop() {
        if expanded {
            visiting.remove(uri);
            complete.insert(uri);
        } else if !complete.contains(uri) {
            if !visiting.insert(uri) {
                return Err(VocabularyError::HierarchyCycle(uri.to_owned()));
            }
            stack.push((uri, true));
            stack.extend(
                concepts[uri]
                    .broader
                    .iter()
                    .map(|broader| (broader.as_str(), false)),
            );
        }
    }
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
