//! Merge-preserving XMP writer (task 0428).
//!
//! [`merge_xmp`] adds annotation fields to an XMP sidecar (or creates one) without damaging what
//! other tools wrote. It works on the text, never on a re-serialised tree: new property elements
//! are spliced into the first `rdf:Description`, so every other byte (other namespaces, Lightroom,
//! digiKam and darktable data, comments, processing instructions, attribute or element form,
//! indentation) stays as it was. Rules:
//!
//! - A field that is already present in any form (attribute or element, in any `rdf:Description`,
//!   empty or not) is never touched, whatever the new value is.
//! - Nothing to add means the bytes come back unchanged.
//! - An existing document that is malformed, not UTF-8 or not XMP is an error: it is never
//!   replaced. The result is parsed again with [`parse_xmp`] before it is returned.

use std::io::Cursor;

use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use thiserror::Error;

use crate::xmp_import::{FaceRegion, MAX_XMP_BYTES, RegionKind, XmpError, parse_xmp};

const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
const NS_LR: &str = "http://ns.adobe.com/lightroom/1.0/";
const NS_IPTC_EXT: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
const NS_MWG_RS: &str = "http://www.metadataworkinggroup.com/schemas/regions/";
const NS_ST_DIM: &str = "http://ns.adobe.com/xap/1.0/sType/Dimensions#";
const NS_ST_AREA: &str = "http://ns.adobe.com/xmp/sType/Area#";

/// Most values of one list field that are written.
const MAX_LIST_VALUES: usize = 512;
/// Longest single value written, in characters.
const MAX_VALUE_CHARS: usize = 4096;

/// A field this writer can add.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum XmpField {
    /// `dc:description`.
    Description,
    /// `dc:subject`.
    Tags,
    /// `lr:hierarchicalSubject`.
    HierarchicalTags,
    /// `Iptc4xmpExt:PersonInImage`.
    Persons,
    /// `mwg-rs:Regions`.
    Regions,
}

/// Face regions to add, with the size of the (upright) image they are relative to. MWG requires
/// the dimensions next to the regions.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionAdditions {
    /// Width and height of the image in pixels.
    pub applied_to: (u32, u32),
    /// The regions; centre-based, normalised.
    pub regions: Vec<FaceRegion>,
}

/// What to add. A field left empty is not written.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct XmpAdditions {
    /// The caption.
    pub description: Option<String>,
    /// Flat keywords.
    pub tags: Vec<String>,
    /// Hierarchical keyword paths.
    pub hierarchical_tags: Vec<String>,
    /// Names of the people in the image.
    pub persons: Vec<String>,
    /// Face regions with names.
    pub regions: Option<RegionAdditions>,
}

/// The result of a merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmpMerge {
    /// The document to store; identical to the input when nothing was added.
    pub bytes: Vec<u8>,
    /// The fields that were added.
    pub added: Vec<XmpField>,
    /// Requested fields that were not written because the document already has them.
    pub skipped: Vec<XmpField>,
}

impl XmpMerge {
    /// Whether the document changed.
    #[must_use]
    pub fn changed(&self) -> bool {
        !self.added.is_empty()
    }
}

/// Why the sidecar could not be written.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum XmpWriteError {
    /// The existing document cannot be read, so it is left alone.
    #[error("the existing XMP cannot be merged: {0}")]
    Existing(#[from] XmpError),
    /// The merged document would be larger than [`MAX_XMP_BYTES`].
    #[error("the merged XMP would be larger than {MAX_XMP_BYTES} bytes")]
    TooLarge,
    /// The merge produced a document that does not parse (a bug); nothing is written.
    #[error("the merged XMP did not validate: {0}")]
    Invalid(String),
}

/// Adds the missing fields of `additions` to `existing` (an XMP document), or to a new document
/// when there is none.
///
/// # Errors
///
/// [`XmpWriteError`] for an existing document that is unusable, or a result that is too large or
/// fails validation.
pub fn merge_xmp(
    existing: Option<&[u8]>,
    additions: &XmpAdditions,
) -> Result<XmpMerge, XmpWriteError> {
    let additions = clean(additions);
    let original = match existing {
        Some(bytes) => bytes.to_vec(),
        None => new_document().into_bytes(),
    };
    let bom = if original.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    if original.len() > MAX_XMP_BYTES {
        return Err(XmpError::TooLarge.into());
    }
    let text = std::str::from_utf8(&original[bom..]).map_err(|_| XmpError::UnsupportedEncoding)?;
    // Validates the existing document (and rejects a non-XMP one) before anything is spliced.
    parse_xmp(&original)?;
    let layout = scan(text)?;

    let wanted = [
        (XmpField::Description, additions.description.is_some()),
        (XmpField::Tags, !additions.tags.is_empty()),
        (
            XmpField::HierarchicalTags,
            !additions.hierarchical_tags.is_empty(),
        ),
        (XmpField::Persons, !additions.persons.is_empty()),
        (XmpField::Regions, additions.regions.is_some()),
    ];
    let mut added = Vec::new();
    let mut skipped = Vec::new();
    for (field, requested) in wanted {
        if !requested {
            continue;
        }
        if layout.present.contains(&field) {
            skipped.push(field);
        } else {
            added.push(field);
        }
    }
    if added.is_empty() {
        return Ok(XmpMerge {
            bytes: if existing.is_some() {
                original
            } else {
                // Nothing to add and nothing to extend: no document is created.
                Vec::new()
            },
            added,
            skipped,
        });
    }

    let mut properties = String::new();
    let scope = &layout.scope;
    for field in &added {
        properties.push_str(&render(*field, &additions, scope));
    }
    let mut out = String::with_capacity(text.len() + properties.len() + 64);
    match &layout.target {
        Target::Open { content_end } => {
            out.push_str(&text[..*content_end]);
            out.push_str(&properties);
            out.push_str(&text[*content_end..]);
        }
        Target::SelfClosed {
            slash_at,
            end,
            qname,
        } => {
            out.push_str(&text[..*slash_at]);
            out.push('>');
            out.push_str(&properties);
            out.push_str("</");
            out.push_str(qname);
            out.push('>');
            out.push_str(&text[*end..]);
        }
        Target::NewDescription { insert_at } => {
            out.push_str(&text[..*insert_at]);
            out.push_str(&new_description(&properties, &layout.rdf_prefix));
            out.push_str(&text[*insert_at..]);
        }
        Target::NewDescriptionInEmptyRdf {
            slash_at,
            end,
            qname,
        } => {
            out.push_str(&text[..*slash_at]);
            out.push('>');
            out.push_str(&new_description(&properties, &layout.rdf_prefix));
            out.push_str("</");
            out.push_str(qname);
            out.push('>');
            out.push_str(&text[*end..]);
        }
    }
    let mut bytes = Vec::with_capacity(out.len() + bom);
    bytes.extend_from_slice(&original[..bom]);
    bytes.extend_from_slice(out.as_bytes());
    if bytes.len() > MAX_XMP_BYTES {
        return Err(XmpWriteError::TooLarge);
    }
    parse_xmp(&bytes).map_err(|error| XmpWriteError::Invalid(error.to_string()))?;
    Ok(XmpMerge {
        bytes,
        added,
        skipped,
    })
}

pub(crate) fn new_description(properties: &str, rdf_prefix: &str) -> String {
    let name = qualify(rdf_prefix, "Description");
    let about = qualify(rdf_prefix, "about");
    format!("<{name} {about}=\"\">{properties}</{name}>")
}

pub(crate) fn new_document() -> String {
    // The packet wrapper Adobe tools expect; the BOM in `begin` is the marker's own.
    "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
     <x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"Procyon\">\n \
     <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n \
     </rdf:RDF>\n\
     </x:xmpmeta>\n\
     <?xpacket end=\"w\"?>\n"
        .to_owned()
}

// --- cleaning --------------------------------------------------------------------------------

fn clean_text(value: &str) -> String {
    value
        .chars()
        .filter(|c| matches!(c, '\t' | '\n' | '\r') || !c.is_control())
        .take(MAX_VALUE_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn clean_list(values: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for value in values {
        let value = clean_text(value);
        if !value.is_empty() && !out.contains(&value) && out.len() < MAX_LIST_VALUES {
            out.push(value);
        }
    }
    out
}

fn clean(additions: &XmpAdditions) -> XmpAdditions {
    XmpAdditions {
        description: additions
            .description
            .as_deref()
            .map(clean_text)
            .filter(|text| !text.is_empty()),
        tags: clean_list(&additions.tags),
        hierarchical_tags: clean_list(&additions.hierarchical_tags),
        persons: clean_list(&additions.persons),
        regions: additions
            .regions
            .as_ref()
            .filter(|regions| {
                regions.applied_to.0 > 0 && regions.applied_to.1 > 0 && !regions.regions.is_empty()
            })
            .map(|regions| RegionAdditions {
                applied_to: regions.applied_to,
                regions: regions
                    .regions
                    .iter()
                    .take(MAX_LIST_VALUES)
                    .cloned()
                    .collect(),
            }),
    }
}

// --- scanning --------------------------------------------------------------------------------

enum Target {
    /// Insert before this byte offset (the `</rdf:Description>` of the first description).
    Open { content_end: usize },
    /// The first description is `<... />`: turn `/>` (at `slash_at`) into `>...</qname>`.
    SelfClosed {
        slash_at: usize,
        end: usize,
        qname: String,
    },
    /// The RDF element has no description: add a whole one before this offset.
    NewDescription { insert_at: usize },
    /// `<rdf:RDF/>`: open it and add a description.
    NewDescriptionInEmptyRdf {
        slash_at: usize,
        end: usize,
        qname: String,
    },
}

struct Layout {
    target: Target,
    present: Vec<XmpField>,
    /// Prefix bindings in scope at the insertion point, innermost last.
    scope: Vec<(String, String)>,
    rdf_prefix: String,
}

fn field_of(ns: &str, local: &str) -> Option<XmpField> {
    match (ns, local) {
        (NS_DC, "description") => Some(XmpField::Description),
        (NS_DC, "subject") => Some(XmpField::Tags),
        (NS_LR, "hierarchicalSubject") => Some(XmpField::HierarchicalTags),
        (NS_IPTC_EXT, "PersonInImage") => Some(XmpField::Persons),
        (NS_MWG_RS, "Regions") => Some(XmpField::Regions),
        _ => None,
    }
}

pub(crate) fn namespace_of(result: &ResolveResult<'_>) -> String {
    match result {
        ResolveResult::Bound(namespace) => namespace.as_ref().to_owned(),
        ResolveResult::Unbound | ResolveResult::Unknown(_) => String::new(),
    }
}

pub(crate) fn declarations(start: &BytesStart<'_>) -> Vec<(String, String)> {
    start
        .attributes()
        .flatten()
        .filter_map(|attribute| {
            let key: &str = attribute.key.as_ref();
            let prefix = if key == "xmlns" {
                String::new()
            } else {
                key.strip_prefix("xmlns:")?.to_owned()
            };
            let value = attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()?
                .into_owned();
            Some((prefix, value))
        })
        .collect()
}

pub(crate) fn qname_of(start: &BytesStart<'_>) -> String {
    start.name().as_ref().to_owned()
}

pub(crate) fn prefix_of(qname: &str) -> &str {
    qname.split_once(':').map_or("", |(prefix, _)| prefix)
}

pub(crate) fn flatten(
    scopes: &[Vec<(String, String)>],
    own: &[(String, String)],
) -> Vec<(String, String)> {
    scopes.iter().flatten().chain(own.iter()).cloned().collect()
}

fn mark(field: XmpField, present: &mut Vec<XmpField>) {
    if !present.contains(&field) {
        present.push(field);
    }
}

/// Where the property elements go and what the document already has.
#[allow(clippy::too_many_lines)]
fn scan(text: &str) -> Result<Layout, XmpError> {
    let malformed = |error: &dyn std::fmt::Display| XmpError::Malformed(error.to_string());
    let mut reader = NsReader::from_str(text);
    let mut scopes: Vec<Vec<(String, String)>> = Vec::new();
    let mut present: Vec<XmpField> = Vec::new();
    let mut rdf_depth: Option<usize> = None;
    let mut rdf_prefix = String::from("rdf");
    let mut rdf_scope: Vec<(String, String)> = Vec::new();
    let mut rdf_empty: Option<(usize, usize, String)> = None;
    let mut rdf_close: Option<usize> = None;
    let mut first: Option<(Target, Vec<(String, String)>)> = None;
    let mut first_open_depth: Option<usize> = None;
    let mut pending_scope: Vec<(String, String)> = Vec::new();
    loop {
        let before = usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX);
        let (resolved, event) = reader.read_resolved_event().map_err(|e| malformed(&e))?;
        let ns = namespace_of(&resolved);
        let after = usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX);
        match event {
            Event::Start(start) | Event::Empty(start) => {
                let is_empty = text.get(..after).is_some_and(|read| read.ends_with("/>"));
                let depth = scopes.len();
                let local = start.local_name().as_ref().to_owned();
                let own = declarations(&start);
                let is_rdf = rdf_depth.is_none() && ns == NS_RDF && local == "RDF";
                let in_rdf = rdf_depth.is_some_and(|d| depth == d + 1);
                let is_description = in_rdf && ns == NS_RDF && local == "Description";
                let in_description = rdf_depth.is_some_and(|d| depth == d + 2);
                if is_rdf {
                    rdf_depth = Some(depth);
                    let qname = qname_of(&start);
                    rdf_prefix = prefix_of(&qname).to_owned();
                    rdf_scope = flatten(&scopes, &own);
                    if is_empty {
                        rdf_empty = Some((after.saturating_sub(2), after, qname));
                    }
                }
                if is_description {
                    for attribute in start.attributes().flatten() {
                        let key = attribute.key.as_ref();
                        if key == "xmlns" || key.starts_with("xmlns:") {
                            continue;
                        }
                        let (ans, alocal) = reader.resolver().resolve_attribute(attribute.key);
                        let alocal = alocal.as_ref().to_owned();
                        if let Some(field) = field_of(&namespace_of(&ans), &alocal) {
                            mark(field, &mut present);
                        }
                    }
                    if first.is_none() {
                        let scope = flatten(&scopes, &own);
                        if is_empty {
                            first = Some((
                                Target::SelfClosed {
                                    slash_at: after.saturating_sub(2),
                                    end: after,
                                    qname: qname_of(&start),
                                },
                                scope,
                            ));
                        } else {
                            first_open_depth = Some(depth);
                            pending_scope = scope;
                        }
                    }
                }
                if in_description && let Some(field) = field_of(&ns, &local) {
                    mark(field, &mut present);
                }
                if !is_empty {
                    scopes.push(own);
                }
            }
            Event::End(_) => {
                scopes.pop();
                let depth = scopes.len();
                if first_open_depth == Some(depth) && first.is_none() {
                    first = Some((
                        Target::Open {
                            content_end: before,
                        },
                        std::mem::take(&mut pending_scope),
                    ));
                }
                if rdf_depth == Some(depth) {
                    rdf_close = Some(before);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if rdf_depth.is_none() {
        return Err(XmpError::NotXmp);
    }
    let (target, scope) = match first {
        Some(found) => found,
        None => match (rdf_empty, rdf_close) {
            (Some((slash_at, end, qname)), _) => (
                Target::NewDescriptionInEmptyRdf {
                    slash_at,
                    end,
                    qname,
                },
                rdf_scope,
            ),
            (None, Some(insert_at)) => (Target::NewDescription { insert_at }, rdf_scope),
            (None, None) => return Err(XmpError::NotXmp),
        },
    };
    Ok(Layout {
        target,
        present,
        scope,
        rdf_prefix,
    })
}

// --- rendering -------------------------------------------------------------------------------

pub(crate) fn qualify(prefix: &str, local: &str) -> String {
    if prefix.is_empty() {
        local.to_owned()
    } else {
        format!("{prefix}:{local}")
    }
}

pub(crate) fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// Chooses prefixes for the namespaces one inserted property uses, declaring those the document
/// does not bind (on the property's own element, so nothing else is touched).
pub(crate) struct Prefixes<'a> {
    scope: &'a [(String, String)],
    declared: Vec<(String, String)>,
}

impl<'a> Prefixes<'a> {
    pub(crate) fn new(scope: &'a [(String, String)]) -> Self {
        Self {
            scope,
            declared: Vec::new(),
        }
    }

    fn effective(&self, prefix: &str) -> Option<&str> {
        self.scope
            .iter()
            .rev()
            .find(|(candidate, _)| candidate == prefix)
            .map(|(_, uri)| uri.as_str())
    }

    pub(crate) fn of(&mut self, uri: &str, preferred: &str) -> String {
        if let Some((prefix, _)) = self.declared.iter().find(|(_, declared)| declared == uri) {
            return prefix.clone();
        }
        if let Some((prefix, _)) = self.scope.iter().rev().find(|(prefix, bound)| {
            !prefix.is_empty() && bound == uri && self.effective(prefix) == Some(uri)
        }) {
            return prefix.clone();
        }
        let mut prefix = preferred.to_owned();
        let mut n = 1;
        while self.declared.iter().any(|(taken, _)| *taken == prefix) {
            n += 1;
            prefix = format!("{preferred}{n}");
        }
        self.declared.push((prefix.clone(), uri.to_owned()));
        prefix
    }

    pub(crate) fn declarations(&self) -> String {
        self.declared
            .iter()
            .map(|(prefix, uri)| format!(" xmlns:{prefix}=\"{}\"", escape(uri)))
            .collect()
    }
}

fn bag(rdf: &str, items: &[String]) -> String {
    let li = qualify(rdf, "li");
    let container = qualify(rdf, "Bag");
    let items: String = items
        .iter()
        .map(|item| format!("<{li}>{}</{li}>", escape(item)))
        .collect();
    format!("<{container}>{items}</{container}>")
}

fn property(
    scope: &[(String, String)],
    uri: &str,
    preferred: &str,
    local: &str,
    body: impl FnOnce(&str) -> String,
) -> String {
    let mut prefixes = Prefixes::new(scope);
    let prefix = prefixes.of(uri, preferred);
    let rdf = prefixes.of(NS_RDF, "rdf");
    let inner = body(&rdf);
    let name = qualify(&prefix, local);
    format!("<{name}{}>{inner}</{name}>\n", prefixes.declarations())
}

fn number(value: f64) -> String {
    let text = format!("{value:.5}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn region_kind_name(kind: &RegionKind) -> &str {
    match kind {
        RegionKind::Face => "Face",
        RegionKind::Pet => "Pet",
        RegionKind::Focus => "Focus",
        RegionKind::BarCode => "BarCode",
        RegionKind::Other(name) => name,
    }
}

fn render_regions(scope: &[(String, String)], regions: &RegionAdditions) -> String {
    let mut prefixes = Prefixes::new(scope);
    let mwg = prefixes.of(NS_MWG_RS, "mwg-rs");
    let rdf = prefixes.of(NS_RDF, "rdf");
    let dim = prefixes.of(NS_ST_DIM, "stDim");
    let area = prefixes.of(NS_ST_AREA, "stArea");
    let li = qualify(&rdf, "li");
    let description = qualify(&rdf, "Description");
    let mut list = String::new();
    for region in &regions.regions {
        let name = region
            .name
            .as_deref()
            .map(clean_text)
            .filter(|name| !name.is_empty())
            .map(|name| format!(" {mwg}:Name=\"{}\"", escape(&name)))
            .unwrap_or_default();
        let kind = escape(region_kind_name(&region.kind));
        list.push_str(&format!(
            "<{li}><{description}{name} {mwg}:Type=\"{kind}\"><{mwg}:Area {area}:x=\"{}\" {area}:y=\"{}\" {area}:w=\"{}\" {area}:h=\"{}\" {area}:unit=\"normalized\"/></{description}></{li}>",
            number(region.area.x),
            number(region.area.y),
            number(region.area.w),
            number(region.area.h),
        ));
    }
    let bag = qualify(&rdf, "Bag");
    let parse_type = qualify(&rdf, "parseType");
    format!(
        "<{mwg}:Regions{decls} {parse_type}=\"Resource\"><{mwg}:AppliedToDimensions {dim}:w=\"{}\" {dim}:h=\"{}\" {dim}:unit=\"pixel\"/><{mwg}:RegionList><{bag}>{list}</{bag}></{mwg}:RegionList></{mwg}:Regions>\n",
        regions.applied_to.0,
        regions.applied_to.1,
        decls = prefixes.declarations(),
    )
}

fn render(field: XmpField, additions: &XmpAdditions, scope: &[(String, String)]) -> String {
    match field {
        XmpField::Description => {
            let text = additions.description.clone().unwrap_or_default();
            property(scope, NS_DC, "dc", "description", |rdf| {
                let alt = qualify(rdf, "Alt");
                let li = qualify(rdf, "li");
                format!(
                    "<{alt}><{li} xml:lang=\"x-default\">{}</{li}></{alt}>",
                    escape(&text)
                )
            })
        }
        XmpField::Tags => property(scope, NS_DC, "dc", "subject", |rdf| {
            bag(rdf, &additions.tags)
        }),
        XmpField::HierarchicalTags => property(scope, NS_LR, "lr", "hierarchicalSubject", |rdf| {
            bag(rdf, &additions.hierarchical_tags)
        }),
        XmpField::Persons => property(scope, NS_IPTC_EXT, "Iptc4xmpExt", "PersonInImage", |rdf| {
            bag(rdf, &additions.persons)
        }),
        XmpField::Regions => additions
            .regions
            .as_ref()
            .map(|regions| render_regions(scope, regions))
            .unwrap_or_default(),
    }
}

/// Width and height of the image as it is displayed (EXIF orientation applied), read from the
/// leading bytes of the file. `None` when the size cannot be told from them.
#[must_use]
pub fn upright_image_size(header: &[u8]) -> Option<(u32, u32)> {
    let reader = image::ImageReader::new(Cursor::new(header))
        .with_guessed_format()
        .ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    let orientation = exif::Reader::new()
        .read_from_container(&mut Cursor::new(header))
        .ok()
        .and_then(|exif| {
            exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
                .and_then(|field| field.value.get_uint(0))
        });
    Some(if matches!(orientation, Some(5..=8)) {
        (height, width)
    } else {
        (width, height)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xmp_import::tests::{DARKTABLE, DIGIKAM, LIGHTROOM};
    use crate::xmp_import::{NormalizedBox, PhotoAnnotations};

    fn region(name: &str, x: f64, y: f64) -> FaceRegion {
        FaceRegion {
            name: Some(name.to_owned()),
            kind: RegionKind::Face,
            area: NormalizedBox {
                x,
                y,
                w: 0.1,
                h: 0.2,
            },
        }
    }

    fn everything() -> XmpAdditions {
        XmpAdditions {
            description: Some("Generated & <new> \"caption\"".to_owned()),
            tags: vec!["dog".to_owned(), "beach".to_owned()],
            hierarchical_tags: vec!["Animals|Dog".to_owned()],
            persons: vec!["Carol".to_owned()],
            regions: Some(RegionAdditions {
                applied_to: (4000, 3000),
                regions: vec![region("Carol", 0.5, 0.25)],
            }),
        }
    }

    fn parsed(bytes: &[u8]) -> PhotoAnnotations {
        parse_xmp(bytes).expect("merged document parses")
    }

    #[test]
    fn a_new_sidecar_carries_every_field_and_round_trips_through_the_importer() {
        let merge = merge_xmp(None, &everything()).expect("merge");
        assert_eq!(merge.added.len(), 5);
        let text = String::from_utf8(merge.bytes.clone()).expect("utf-8");
        assert!(text.starts_with("<?xpacket begin="));
        let annotations = parsed(&merge.bytes);
        assert_eq!(
            annotations.description.as_deref(),
            Some("Generated & <new> \"caption\"")
        );
        assert_eq!(annotations.tags, ["dog", "beach"]);
        assert_eq!(annotations.hierarchical_tags, ["Animals|Dog"]);
        assert_eq!(annotations.persons, ["Carol"]);
        assert_eq!(annotations.face_regions.len(), 1);
        let face = &annotations.face_regions[0];
        assert_eq!(face.name.as_deref(), Some("Carol"));
        assert_eq!(face.kind, RegionKind::Face);
        assert!((face.area.x - 0.5).abs() < 1e-6 && (face.area.y - 0.25).abs() < 1e-6);
        // Writing the same thing again into what was written changes nothing.
        let again = merge_xmp(Some(&merge.bytes), &everything()).expect("merge");
        assert_eq!(again.bytes, merge.bytes);
        assert!(again.added.is_empty());
        assert_eq!(again.skipped.len(), 5);
    }

    #[test]
    fn nothing_to_add_returns_the_bytes_unchanged() {
        for fixture in [LIGHTROOM, DIGIKAM, DARKTABLE] {
            let merge = merge_xmp(Some(fixture.as_bytes()), &XmpAdditions::default()).unwrap();
            assert_eq!(merge.bytes, fixture.as_bytes());
            assert!(!merge.changed());
        }
        let blank = merge_xmp(None, &XmpAdditions::default()).unwrap();
        assert!(blank.bytes.is_empty() && !blank.changed());
    }

    #[test]
    fn a_complete_lightroom_sidecar_is_never_overwritten() {
        let merge = merge_xmp(Some(LIGHTROOM.as_bytes()), &everything()).expect("merge");
        assert_eq!(merge.bytes, LIGHTROOM.as_bytes());
        assert!(merge.added.is_empty());
        assert_eq!(merge.skipped.len(), 5);
    }

    /// The original text must survive as a prefix and a suffix around the spliced block.
    fn assert_only_inserted(original: &str, merged: &[u8]) {
        let merged = std::str::from_utf8(merged).expect("utf-8");
        let split = original
            .rfind("</rdf:Description>")
            .expect("closing description");
        let (head, tail) = original.split_at(split);
        assert!(merged.starts_with(head), "head changed:\n{merged}");
        assert!(merged.ends_with(tail), "tail changed:\n{merged}");
    }

    #[test]
    fn digikam_gets_the_missing_fields_and_keeps_every_other_byte() {
        let merge = merge_xmp(Some(DIGIKAM.as_bytes()), &everything()).expect("merge");
        assert_eq!(
            merge.added,
            [
                XmpField::Description,
                XmpField::HierarchicalTags,
                XmpField::Persons
            ]
        );
        assert_eq!(merge.skipped, [XmpField::Tags, XmpField::Regions]);
        assert_only_inserted(DIGIKAM, &merge.bytes);
        let annotations = parsed(&merge.bytes);
        assert_eq!(annotations.tags, ["sunset"]);
        assert_eq!(annotations.face_regions.len(), 2);
        assert_eq!(annotations.face_regions[0].name.as_deref(), Some("Bob"));
        assert_eq!(annotations.persons, ["Carol"]);
        assert_eq!(annotations.hierarchical_tags, ["Animals|Dog"]);
        assert!(annotations.description.is_some());
    }

    #[test]
    fn darktable_attribute_form_and_history_survive() {
        let merge = merge_xmp(Some(DARKTABLE.as_bytes()), &everything()).expect("merge");
        // The description is an attribute, the subject an element: both count as present.
        assert_eq!(merge.skipped, [XmpField::Description, XmpField::Tags]);
        assert_only_inserted(DARKTABLE, &merge.bytes);
        let text = String::from_utf8(merge.bytes.clone()).unwrap();
        assert!(
            text.contains(
                r#"<darktable:history><rdf:Seq><rdf:li darktable:operation="exposure"/>"#
            )
        );
        let annotations = parsed(&merge.bytes);
        assert_eq!(
            annotations.description.as_deref(),
            Some("Plain attribute caption")
        );
        assert_eq!(annotations.tags, ["macro"]);
        assert_eq!(annotations.persons, ["Carol"]);
    }

    #[test]
    fn a_bound_prefix_is_reused_and_others_are_declared_locally() {
        let doc = r#"<?xml version="1.0"?>
<!-- keep me -->
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:purl="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="4"/>
</rdf:RDF></x:xmpmeta>"#;
        let additions = XmpAdditions {
            tags: vec!["a".to_owned()],
            persons: vec!["P".to_owned()],
            ..XmpAdditions::default()
        };
        let merge = merge_xmp(Some(doc.as_bytes()), &additions).expect("merge");
        let text = String::from_utf8(merge.bytes.clone()).unwrap();
        assert!(text.contains("<purl:subject>"), "{text}");
        assert!(text.contains("<!-- keep me -->"));
        assert!(text.contains(r#"<Iptc4xmpExt:PersonInImage xmlns:Iptc4xmpExt="#));
        let annotations = parsed(&merge.bytes);
        assert_eq!(annotations.rating, Some(4));
        assert_eq!(annotations.tags, ["a"]);
        assert_eq!(annotations.persons, ["P"]);
    }

    #[test]
    fn an_rdf_element_without_a_description_gets_one() {
        for doc in [
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/></x:xmpmeta>"#,
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
</rdf:RDF></x:xmpmeta>"#,
        ] {
            let merge = merge_xmp(Some(doc.as_bytes()), &everything()).expect("merge");
            let annotations = parsed(&merge.bytes);
            assert_eq!(annotations.tags, ["dog", "beach"]);
            assert_eq!(annotations.face_regions.len(), 1);
        }
    }

    #[test]
    fn a_field_in_a_second_description_counts_as_present() {
        let doc = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about=""/>
 <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:subject><rdf:Bag/></dc:subject></rdf:Description>
</rdf:RDF></x:xmpmeta>"#;
        let merge = merge_xmp(Some(doc.as_bytes()), &everything()).expect("merge");
        assert!(merge.skipped.contains(&XmpField::Tags));
        assert!(merge.added.contains(&XmpField::Description));
        let annotations = parsed(&merge.bytes);
        assert!(annotations.tags.is_empty());
        assert!(annotations.description.is_some());
    }

    #[test]
    fn unusable_existing_documents_are_refused_not_replaced() {
        let additions = everything();
        assert!(matches!(
            merge_xmp(Some(b"<x:xmpmeta"), &additions),
            Err(XmpWriteError::Existing(XmpError::Malformed(_)))
        ));
        assert!(matches!(
            merge_xmp(Some(b"<a><b/></a>"), &additions),
            Err(XmpWriteError::Existing(XmpError::NotXmp))
        ));
        assert!(matches!(
            merge_xmp(Some(&[0xFF, 0xFE, b'<', 0]), &additions),
            Err(XmpWriteError::Existing(XmpError::UnsupportedEncoding))
        ));
        let huge = vec![b' '; MAX_XMP_BYTES + 1];
        assert!(matches!(
            merge_xmp(Some(&huge), &additions),
            Err(XmpWriteError::Existing(XmpError::TooLarge))
        ));
    }

    #[test]
    fn a_byte_order_mark_is_kept() {
        let mut doc = vec![0xEF, 0xBB, 0xBF];
        doc.extend_from_slice(DIGIKAM.as_bytes());
        let merge = merge_xmp(Some(&doc), &everything()).expect("merge");
        assert!(merge.bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(parsed(&merge.bytes).persons, ["Carol"]);
    }

    #[test]
    fn values_are_cleaned_and_duplicates_dropped() {
        let additions = XmpAdditions {
            description: Some("  \u{7}  ".to_owned()),
            tags: vec![
                " a ".to_owned(),
                "a".to_owned(),
                String::new(),
                "b\u{0}".to_owned(),
            ],
            ..XmpAdditions::default()
        };
        let merge = merge_xmp(None, &additions).expect("merge");
        assert_eq!(merge.added, [XmpField::Tags]);
        assert_eq!(parsed(&merge.bytes).tags, ["a", "b"]);
    }

    #[test]
    fn upright_size_reads_the_header() {
        let mut png = Vec::new();
        image::DynamicImage::new_rgb8(7, 3)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(upright_image_size(&png), Some((7, 3)));
        assert_eq!(upright_image_size(b"not an image"), None);
    }
}
