//! The part of JSON-LD that SKOS tools write: flat `@context` prefixes and plain node objects.
//!
//! This is deliberately not a JSON-LD processor. Anything outside the subset is refused by name, so
//! nothing is silently misread.

use std::collections::HashMap;

use oxrdf::{BlankNode, Literal, NamedNode, NamedOrBlankNode, Term, Triple};
use serde_json::{Map, Value};

use super::super::VocabularyError;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
/// Deepest nesting of embedded nodes.
const MAX_DEPTH: usize = 32;

fn unsupported(feature: &str) -> VocabularyError {
    VocabularyError::Malformed(format!(
        "this JSON-LD uses {feature}, which is not supported"
    ))
}

#[derive(Default)]
struct Reader {
    prefixes: HashMap<String, String>,
    vocabulary: Option<String>,
    language: Option<String>,
    triples: Vec<Triple>,
    blank_nodes: u64,
}

pub(super) fn triples(source: &str) -> Result<Vec<Triple>, VocabularyError> {
    let document: Value = serde_json::from_str(source)
        .map_err(|error| VocabularyError::Malformed(error.to_string()))?;
    let mut reader = Reader::default();
    let nodes = match &document {
        Value::Array(nodes) => nodes.iter().collect(),
        Value::Object(object) => {
            if let Some(context) = object.get("@context") {
                reader.context(context)?;
            }
            match object.get("@graph") {
                Some(Value::Array(nodes)) => nodes.iter().collect(),
                Some(_) => return Err(unsupported("a `@graph` that is not a list")),
                None => vec![&document],
            }
        }
        _ => {
            return Err(unsupported(
                "a top-level value that is not an object or list",
            ));
        }
    };
    for node in nodes {
        let Value::Object(node) = node else {
            return Err(unsupported("a graph entry that is not an object"));
        };
        reader.node(node, 0)?;
    }
    Ok(reader.triples)
}

impl Reader {
    fn context(&mut self, context: &Value) -> Result<(), VocabularyError> {
        let Value::Object(context) = context else {
            return Err(unsupported("a remote or multiple `@context`"));
        };
        for (term, value) in context {
            let Value::String(value) = value else {
                return Err(unsupported("expanded term definitions in `@context`"));
            };
            match term.as_str() {
                "@vocab" => self.vocabulary = Some(value.clone()),
                "@language" => self.language = Some(value.clone()),
                term if term.starts_with('@') => {
                    return Err(unsupported(&format!("`{term}` in `@context`")));
                }
                _ => {
                    self.prefixes.insert(term.clone(), value.clone());
                }
            }
        }
        Ok(())
    }

    fn expand(&self, name: &str) -> String {
        if let Some(full) = self.prefixes.get(name) {
            return full.clone();
        }
        match name.split_once(':') {
            Some((prefix, rest)) if !rest.starts_with("//") => self
                .prefixes
                .get(prefix)
                .map_or_else(|| name.to_owned(), |base| format!("{base}{rest}")),
            Some(_) => name.to_owned(),
            None => self
                .vocabulary
                .as_ref()
                .map_or_else(|| name.to_owned(), |base| format!("{base}{name}")),
        }
    }

    fn iri(&self, name: &str) -> Result<NamedNode, VocabularyError> {
        NamedNode::new(self.expand(name))
            .map_err(|_| VocabularyError::Malformed(format!("`{name}` is not an IRI")))
    }

    fn blank(&mut self) -> BlankNode {
        self.blank_nodes += 1;
        BlankNode::new_unchecked(format!("json{}", self.blank_nodes))
    }

    fn node(
        &mut self,
        node: &Map<String, Value>,
        depth: usize,
    ) -> Result<NamedOrBlankNode, VocabularyError> {
        if depth > MAX_DEPTH {
            return Err(unsupported("nodes nested this deeply"));
        }
        let subject: NamedOrBlankNode = match node.get("@id") {
            Some(Value::String(id)) if !id.starts_with("_:") => self.iri(id)?.into(),
            Some(Value::String(id)) => BlankNode::new(&id[2..])
                .map_err(|_| unsupported("this blank node name"))?
                .into(),
            Some(_) => return Err(unsupported("an `@id` that is not a string")),
            None => self.blank().into(),
        };
        for (key, value) in node {
            match key.as_str() {
                "@id" | "@context" => {}
                "@type" => {
                    for kind in list(value) {
                        let Value::String(kind) = kind else {
                            return Err(unsupported("a `@type` that is not a string"));
                        };
                        let kind = self.iri(kind)?;
                        self.triples.push(Triple::new(
                            subject.clone(),
                            NamedNode::new_unchecked(RDF_TYPE),
                            kind,
                        ));
                    }
                }
                key if key.starts_with('@') => return Err(unsupported(&format!("`{key}`"))),
                key => {
                    let predicate = self.iri(key)?;
                    for value in list(value) {
                        if let Some(object) = self.value(value, depth)? {
                            self.triples.push(Triple::new(
                                subject.clone(),
                                predicate.clone(),
                                object,
                            ));
                        }
                    }
                }
            }
        }
        Ok(subject)
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<Option<Term>, VocabularyError> {
        Ok(match value {
            Value::Null => None,
            Value::String(text) => Some(self.literal(text, self.language.clone())?),
            Value::Bool(flag) => Some(Literal::new_simple_literal(flag.to_string()).into()),
            Value::Number(number) => Some(Literal::new_simple_literal(number.to_string()).into()),
            Value::Array(_) => return Err(unsupported("nested lists")),
            Value::Object(object) if object.contains_key("@list") => {
                return Err(unsupported("`@list`"));
            }
            Value::Object(object) => match object.get("@value") {
                Some(Value::String(text)) => {
                    let language = object
                        .get("@language")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    Some(self.literal(text, language)?)
                }
                Some(other) => Some(Literal::new_simple_literal(other.to_string()).into()),
                None => Some(match self.node(object, depth + 1)? {
                    NamedOrBlankNode::NamedNode(node) => node.into(),
                    NamedOrBlankNode::BlankNode(node) => node.into(),
                }),
            },
        })
    }

    fn literal(&self, text: &str, language: Option<String>) -> Result<Term, VocabularyError> {
        Ok(match language {
            Some(language) => Literal::new_language_tagged_literal(text, language)
                .map_err(|_| unsupported("an invalid `@language`"))?
                .into(),
            None => Literal::new_simple_literal(text).into(),
        })
    }
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    match value {
        Value::Array(values) => values.iter(),
        other => std::slice::from_ref(other).iter(),
    }
}
