//! Standard SKOS files: Turtle, N-Triples, RDF/XML and a JSON-LD subset (task 0483).
//!
//! Every syntax is read into triples, and one mapping turns triples into concepts.

mod entities;
mod jsonld;
mod mapping;
#[cfg(test)]
mod tests;

use oxrdf::Triple;

use super::VocabularyError;
pub(super) use mapping::SkosGraph;

/// Most triples one file may hold.
const MAX_TRIPLES: usize = 1_000_000;

/// Whether `source` is Procyon's own interchange format rather than RDF.
pub(super) fn is_procyon_json(source: &str) -> bool {
    source.trim_start().starts_with('{')
        && serde_json::from_str::<serde_json::Value>(source)
            .ok()
            .is_none_or(|value| value.get("format").is_some())
}

/// Reads `source` in whichever RDF syntax it is written in.
pub(super) fn parse(source: &str) -> Result<SkosGraph, VocabularyError> {
    let source = source.trim_start_matches('\u{feff}').trim_start();
    let triples = if source.starts_with('{') || source.starts_with('[') && is_json(source) {
        jsonld::triples(source)?
    } else if source.starts_with("<?xml")
        || source.starts_with("<!")
        || source.starts_with("<rdf:")
        || source.starts_with("<RDF")
    {
        rdf_xml(source)?
    } else {
        // A leading `<` also opens an N-Triples line.
        match turtle(source) {
            Ok(triples) => triples,
            Err(error) if source.starts_with('<') && source.contains("xmlns") => {
                rdf_xml(source).map_err(|_| error)?
            }
            Err(error) => return Err(error),
        }
    };
    Ok(SkosGraph::new(&triples))
}

/// `[` also opens a Turtle blank node.
fn is_json(source: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(source).is_ok()
}

fn turtle(source: &str) -> Result<Vec<Triple>, VocabularyError> {
    collect(
        "Turtle",
        oxttl::TurtleParser::new().for_slice(source.as_bytes()),
    )
}

fn rdf_xml(source: &str) -> Result<Vec<Triple>, VocabularyError> {
    entities::check(source)?;
    collect(
        "RDF/XML",
        oxrdfxml::RdfXmlParser::new().for_slice(source.as_bytes()),
    )
}

fn collect<E: std::fmt::Display>(
    syntax: &str,
    parsed: impl Iterator<Item = Result<Triple, E>>,
) -> Result<Vec<Triple>, VocabularyError> {
    let mut triples = Vec::new();
    for triple in parsed {
        let triple =
            triple.map_err(|error| VocabularyError::Malformed(format!("{syntax}: {error}")))?;
        if triples.len() == MAX_TRIPLES {
            return Err(VocabularyError::DocumentTooLarge);
        }
        triples.push(triple);
    }
    Ok(triples)
}
