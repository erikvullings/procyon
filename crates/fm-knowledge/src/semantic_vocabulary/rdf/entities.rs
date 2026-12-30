//! Bounds on XML entities, which the RDF/XML parser expands as it meets them.
//!
//! Thesaurus tools declare entities for namespaces. Anything that could make a small file grow
//! without bound is refused before parsing.

use super::super::VocabularyError;

const MAX_ENTITIES: usize = 64;
const MAX_ENTITY_BYTES: usize = 2_048;
/// Most bytes all references together may expand to.
const MAX_EXPANDED_BYTES: usize = 16 * 1024 * 1024;

fn refused(why: &str) -> VocabularyError {
    VocabularyError::Malformed(format!("RDF/XML: {why}"))
}

pub(super) fn check(source: &str) -> Result<(), VocabularyError> {
    let mut expanded = 0_usize;
    for (index, declaration) in source.split("<!ENTITY").skip(1).enumerate() {
        if index == MAX_ENTITIES {
            return Err(refused("too many entity declarations"));
        }
        let declaration = declaration.trim_start();
        let (name, rest) = declaration
            .split_once(char::is_whitespace)
            .ok_or_else(|| refused("an entity declaration is incomplete"))?;
        let rest = rest.trim_start();
        let quote = rest
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\''));
        let value = quote
            .and_then(|quote| rest[1..].split_once(quote))
            .map(|(value, _)| value)
            .ok_or_else(|| refused("only quoted internal entities are supported"))?;
        if name == "%" || value.contains(['&', '%']) {
            return Err(refused("entities may not refer to other entities"));
        }
        if value.len() > MAX_ENTITY_BYTES {
            return Err(refused("an entity value is too long"));
        }
        let references = source.matches(&format!("&{name};")).count();
        expanded = expanded.saturating_add(references.saturating_mul(value.len()));
        if expanded > MAX_EXPANDED_BYTES {
            return Err(refused("entity references expand to too much text"));
        }
    }
    Ok(())
}
