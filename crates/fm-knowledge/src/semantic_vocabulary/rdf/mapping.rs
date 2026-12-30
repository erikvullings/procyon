//! SKOS triples to Procyon concepts.

use std::collections::{BTreeMap, BTreeSet};

use oxrdf::{NamedOrBlankNode, Term, Triple};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::super::skos::SkosConcept;
use super::super::{VocabularyError, VocabularyId};

const SKOS: &str = "http://www.w3.org/2004/02/skos/core#";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
/// Predicates that name a scheme, best first.
const TITLES: [&str; 4] = [
    "http://purl.org/dc/terms/title",
    "http://purl.org/dc/elements/1.1/title",
    "http://www.w3.org/2004/02/skos/core#prefLabel",
    "http://www.w3.org/2000/01/rdf-schema#label",
];

#[derive(Debug, Clone)]
enum Object {
    Resource(String),
    Text { text: String, language: String },
}

type Properties = BTreeMap<String, Vec<Object>>;

/// The statements of one file, by subject.
pub(in super::super) struct SkosGraph {
    subjects: BTreeMap<String, Properties>,
}

/// One concept scheme of a file.
pub(in super::super) struct Scheme {
    pub uri: String,
    pub name: String,
    pub concepts: usize,
}

/// What one import takes from a file.
pub(in super::super) struct Imported {
    pub id: VocabularyId,
    pub name: String,
    pub concepts: BTreeMap<String, SkosConcept>,
    pub extensions: BTreeMap<String, Value>,
}

impl SkosGraph {
    pub(super) fn new(triples: &[Triple]) -> Self {
        let mut subjects = BTreeMap::<String, Properties>::new();
        for triple in triples {
            let subject = match &triple.subject {
                NamedOrBlankNode::NamedNode(node) => node.as_str().to_owned(),
                NamedOrBlankNode::BlankNode(node) => node.to_string(),
            };
            let object = match &triple.object {
                Term::NamedNode(node) => Object::Resource(node.as_str().to_owned()),
                Term::BlankNode(node) => Object::Resource(node.to_string()),
                Term::Literal(literal) => Object::Text {
                    text: literal.value().to_owned(),
                    language: literal.language().unwrap_or("und").to_owned(),
                },
            };
            subjects
                .entry(subject)
                .or_default()
                .entry(triple.predicate.as_str().to_owned())
                .or_default()
                .push(object);
        }
        Self { subjects }
    }

    fn is_a(&self, subject: &str, class: &str) -> bool {
        let class = format!("{SKOS}{class}");
        resources(self.subjects.get(subject), RDF_TYPE).any(|kind| kind == class)
    }

    fn concept_uris(&self) -> BTreeSet<&str> {
        let pref_label = format!("{SKOS}prefLabel");
        self.subjects
            .iter()
            .filter(|(uri, properties)| {
                !uri.starts_with("_:")
                    && (self.is_a(uri, "Concept")
                        || properties.contains_key(&pref_label)
                            && !["ConceptScheme", "Collection", "OrderedCollection"]
                                .iter()
                                .any(|class| self.is_a(uri, class)))
            })
            .map(|(uri, _)| uri.as_str())
            .collect()
    }

    /// The concepts of one scheme: those it lists or that name it, and what is narrower than
    /// them without naming a scheme of its own.
    fn members<'a>(&'a self, scheme: &str, concepts: &BTreeSet<&'a str>) -> BTreeSet<&'a str> {
        let in_scheme = [format!("{SKOS}inScheme"), format!("{SKOS}topConceptOf")];
        let top = format!("{SKOS}hasTopConcept");
        let own = |uri: &str| {
            in_scheme
                .iter()
                .flat_map(|predicate| resources(self.subjects.get(uri), predicate))
                .collect::<Vec<_>>()
        };
        let mut members = concepts
            .iter()
            .copied()
            .filter(|uri| own(uri).contains(&scheme))
            .collect::<BTreeSet<_>>();
        members.extend(
            resources(self.subjects.get(scheme), &top).filter_map(|uri| concepts.get(uri).copied()),
        );
        let narrower = self.hierarchy(concepts);
        let mut queue = members.iter().copied().collect::<Vec<_>>();
        while let Some(parent) = queue.pop() {
            for child in narrower.get(parent).into_iter().flatten() {
                if own(child).is_empty() && members.insert(child) {
                    queue.push(child);
                }
            }
        }
        members
    }

    /// Narrower concepts by parent, from either direction of the relation.
    fn hierarchy<'a>(
        &'a self,
        concepts: &BTreeSet<&'a str>,
    ) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
        let (broader, narrower) = (format!("{SKOS}broader"), format!("{SKOS}narrower"));
        let mut children = BTreeMap::<&str, BTreeSet<&str>>::new();
        for uri in concepts {
            for parent in resources(self.subjects.get(*uri), &broader) {
                if let Some(parent) = concepts.get(parent) {
                    children.entry(parent).or_default().insert(uri);
                }
            }
            for child in resources(self.subjects.get(*uri), &narrower) {
                if let Some(child) = concepts.get(child) {
                    children.entry(uri).or_default().insert(child);
                }
            }
        }
        children
    }

    fn name_of(&self, uri: &str) -> String {
        for predicate in TITLES {
            let texts = texts(self.subjects.get(uri), predicate).collect::<Vec<_>>();
            let chosen = ["nl", "en", "und"]
                .iter()
                .find_map(|wanted| texts.iter().find(|(_, language)| language == wanted))
                .or_else(|| texts.first());
            if let Some((text, _)) = chosen {
                return (*text).to_owned();
            }
        }
        last_segment(uri).to_owned()
    }

    fn scheme_uris(&self) -> Vec<&str> {
        self.subjects
            .keys()
            .map(String::as_str)
            .filter(|uri| self.is_a(uri, "ConceptScheme"))
            .collect()
    }

    pub(in super::super) fn schemes(&self) -> Vec<Scheme> {
        let concepts = self.concept_uris();
        self.scheme_uris()
            .into_iter()
            .map(|uri| Scheme {
                uri: uri.to_owned(),
                name: self.name_of(uri),
                concepts: self.members(uri, &concepts).len(),
            })
            .collect()
    }

    /// Predicates of concepts that have no place of their own, kept as extensions.
    pub(in super::super) fn unknown_predicates(&self) -> BTreeSet<String> {
        self.concept_uris()
            .into_iter()
            .filter_map(|uri| self.subjects.get(uri))
            .flat_map(|properties| properties.keys())
            .filter(|predicate| !is_known(predicate))
            .cloned()
            .collect()
    }

    /// The concepts of `scheme`, or of the whole file.
    pub(in super::super) fn import(
        &self,
        scheme: Option<&str>,
    ) -> Result<Imported, VocabularyError> {
        let all = self.concept_uris();
        let schemes = self.scheme_uris();
        let chosen = match scheme {
            Some(uri) if schemes.contains(&uri) => self.members(uri, &all),
            Some(uri) => return Err(VocabularyError::UnknownScheme(uri.to_owned())),
            None => all,
        };
        let named = scheme.or_else(|| (schemes.len() == 1).then(|| schemes[0]));
        let mut concepts = chosen
            .iter()
            .map(|uri| ((*uri).to_owned(), self.concept(uri)))
            .collect::<BTreeMap<_, _>>();
        relate(&mut concepts);
        let seed = named.map_or_else(
            || concepts.keys().next().cloned().unwrap_or_default(),
            str::to_owned,
        );
        let mut extensions = BTreeMap::new();
        if let Some(uri) = named {
            extensions.insert(format!("{SKOS}ConceptScheme"), json!(uri));
        }
        Ok(Imported {
            id: id_of(&seed)?,
            name: named.map_or_else(|| "Imported vocabulary".to_owned(), |uri| self.name_of(uri)),
            concepts,
            extensions,
        })
    }

    fn concept(&self, uri: &str) -> SkosConcept {
        let mut concept = SkosConcept {
            uri: uri.to_owned(),
            pref_labels: BTreeMap::new(),
            alt_labels: BTreeMap::new(),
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
        };
        let Some(properties) = self.subjects.get(uri) else {
            return concept;
        };
        // Preferred labels first, so a second one in a language becomes an alternative.
        let mut predicates = properties.iter().collect::<Vec<_>>();
        predicates.sort_by_key(|(predicate, _)| predicate.as_str() != format!("{SKOS}prefLabel"));
        for (predicate, objects) in predicates {
            let local = predicate.strip_prefix(SKOS).unwrap_or_default();
            for object in objects {
                match (local, object) {
                    ("prefLabel", Object::Text { text, language }) => {
                        match concept.pref_labels.get(language) {
                            None => {
                                concept.pref_labels.insert(language.clone(), text.clone());
                            }
                            Some(first) if first != text => {
                                add_label(&mut concept.alt_labels, language, text);
                            }
                            Some(_) => {}
                        }
                    }
                    ("altLabel", Object::Text { text, language }) => {
                        add_label(&mut concept.alt_labels, language, text);
                    }
                    ("hiddenLabel", Object::Text { text, .. }) => {
                        concept.hidden_labels.push(text.clone());
                    }
                    ("definition", Object::Text { text, language }) => {
                        add_note(&mut concept.definitions, language, text);
                    }
                    ("scopeNote", Object::Text { text, language }) => {
                        add_note(&mut concept.scope_notes, language, text);
                    }
                    ("example", Object::Text { text, .. }) => concept.examples.push(text.clone()),
                    ("broader", Object::Resource(target)) => {
                        concept.broader.insert(target.clone());
                    }
                    ("narrower", Object::Resource(target)) => {
                        concept.narrower.insert(target.clone());
                    }
                    ("related", Object::Resource(target)) => {
                        concept.related.insert(target.clone());
                    }
                    _ if matches!(local, "inScheme" | "topConceptOf") => {}
                    _ if predicate == RDF_TYPE => {}
                    _ => {
                        let value = match object {
                            Object::Resource(target) => json!(target),
                            Object::Text { text, language } if language == "und" => json!(text),
                            Object::Text { text, language } => {
                                json!({ "value": text, "language": language })
                            }
                        };
                        if let Value::Array(values) = concept
                            .extensions
                            .entry(predicate.clone())
                            .or_insert_with(|| Value::Array(Vec::new()))
                        {
                            values.push(value);
                        }
                    }
                }
            }
        }
        // Triples have no order; a file must import the same way every time.
        for labels in concept.alt_labels.values_mut() {
            labels.sort();
            labels.dedup();
        }
        concept.hidden_labels.sort();
        concept.examples.sort();
        concept
    }
}

/// Makes both directions of every relation agree and drops those leaving the chosen concepts,
/// which are kept as extensions.
fn relate(concepts: &mut BTreeMap<String, SkosConcept>) {
    let mut broader = BTreeSet::new();
    let mut related = BTreeSet::new();
    for (uri, concept) in concepts.iter_mut() {
        for (name, targets) in [
            ("broader", &mut concept.broader),
            ("narrower", &mut concept.narrower),
            ("related", &mut concept.related),
        ] {
            for target in std::mem::take(targets) {
                if target == *uri {
                    continue;
                }
                match name {
                    "broader" => broader.insert((uri.clone(), target)),
                    "narrower" => broader.insert((target, uri.clone())),
                    _ => related.insert((uri.clone(), target)),
                };
            }
        }
    }
    for (child, parent) in broader {
        if concepts.contains_key(&child) && concepts.contains_key(&parent) {
            if let Some(concept) = concepts.get_mut(&child) {
                concept.broader.insert(parent.clone());
            }
            if let Some(concept) = concepts.get_mut(&parent) {
                concept.narrower.insert(child);
            }
        } else {
            keep_outside(concepts, &child, "broader", &parent);
            keep_outside(concepts, &parent, "narrower", &child);
        }
    }
    for (left, right) in related {
        if concepts.contains_key(&left) && concepts.contains_key(&right) {
            if let Some(concept) = concepts.get_mut(&left) {
                concept.related.insert(right.clone());
            }
            if let Some(concept) = concepts.get_mut(&right) {
                concept.related.insert(left);
            }
        } else {
            keep_outside(concepts, &left, "related", &right);
        }
    }
}

fn keep_outside(
    concepts: &mut BTreeMap<String, SkosConcept>,
    from: &str,
    relation: &str,
    target: &str,
) {
    if let Some(concept) = concepts.get_mut(from)
        && let Value::Array(targets) = concept
            .extensions
            .entry(format!("{SKOS}{relation}"))
            .or_insert_with(|| Value::Array(Vec::new()))
    {
        targets.push(json!(target));
    }
}

fn is_known(predicate: &str) -> bool {
    predicate == RDF_TYPE
        || predicate.strip_prefix(SKOS).is_some_and(|local| {
            matches!(
                local,
                "prefLabel"
                    | "altLabel"
                    | "hiddenLabel"
                    | "definition"
                    | "scopeNote"
                    | "example"
                    | "broader"
                    | "narrower"
                    | "related"
                    | "inScheme"
                    | "topConceptOf"
                    | "exactMatch"
                    | "closeMatch"
            )
        })
}

fn resources<'a>(
    properties: Option<&'a Properties>,
    predicate: &str,
) -> impl Iterator<Item = &'a str> {
    properties
        .and_then(|properties| properties.get(predicate))
        .into_iter()
        .flatten()
        .filter_map(|object| match object {
            Object::Resource(uri) => Some(uri.as_str()),
            Object::Text { .. } => None,
        })
}

fn texts<'a>(
    properties: Option<&'a Properties>,
    predicate: &str,
) -> impl Iterator<Item = (&'a str, &'a str)> {
    properties
        .and_then(|properties| properties.get(predicate))
        .into_iter()
        .flatten()
        .filter_map(|object| match object {
            Object::Text { text, language } => Some((text.as_str(), language.as_str())),
            Object::Resource(_) => None,
        })
}

fn add_label(labels: &mut BTreeMap<String, Vec<String>>, language: &str, text: &str) {
    labels
        .entry(language.to_owned())
        .or_default()
        .push(text.to_owned());
}

fn add_note(notes: &mut BTreeMap<String, String>, language: &str, text: &str) {
    notes
        .entry(language.to_owned())
        .and_modify(|existing| {
            existing.push('\n');
            existing.push_str(text);
        })
        .or_insert_with(|| text.to_owned());
}

fn last_segment(uri: &str) -> &str {
    uri.trim_end_matches(['/', '#'])
        .rsplit(['/', '#', ':'])
        .next()
        .unwrap_or(uri)
}

/// A readable identifier that differs for every IRI.
fn id_of(uri: &str) -> Result<VocabularyId, VocabularyError> {
    let name = last_segment(uri)
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || "-._".contains(*character))
        .take(64)
        .collect::<String>();
    let digest = Sha256::digest(uri.as_bytes());
    let suffix = digest[..4]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let name = if name.is_empty() { "skos" } else { &name };
    VocabularyId::parse(format!("{name}-{suffix}"))
}
