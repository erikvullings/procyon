//! Import of the photo annotations carried by an XMP packet (task 0425).
//!
//! A sidecar (`photo.jpg.xmp`, `photo.xmp`) or the packet embedded in an image is parsed into
//! [`PhotoAnnotations`]: the description (`dc:description`), tags (`dc:subject` and
//! `lr:hierarchicalSubject`), face regions (`mwg-rs:Regions`) and the names listed in
//! `Iptc4xmpExt:PersonInImage`. Pure: no I/O, bounded input, and malformed XMP is a typed
//! [`XmpError`], never a panic.
//!
//! Elements are matched by namespace URI, never by prefix, because writers differ in the prefixes
//! they bind. A property may be written as an attribute of `rdf:Description` or as a child
//! element, as a plain value or inside `rdf:Alt`/`rdf:Bag`/`rdf:Seq`; both forms are handled, as
//! are the two common shapes of an MWG region (`rdf:li` holding either an `rdf:Description` or a
//! `parseType="Resource"` body) and area boxes written as attributes or child elements.

use quick_xml::NsReader;
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use thiserror::Error;

use crate::image_tags::embedded_xmp_packet;

/// Largest XMP document accepted.
pub const MAX_XMP_BYTES: usize = 4 * 1024 * 1024;
/// Deepest element nesting accepted.
const MAX_DEPTH: usize = 64;
/// Most region entries read from one packet.
const MAX_REGIONS: usize = 1024;

const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NS_XML: &str = "http://www.w3.org/XML/1998/namespace";
const NS_XMP: &str = "http://ns.adobe.com/xap/1.0/";
const NS_DC: &str = "http://purl.org/dc/elements/1.1/";
const NS_LR: &str = "http://ns.adobe.com/lightroom/1.0/";
const NS_IPTC_EXT: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
const NS_MWG_RS: &str = "http://www.metadataworkinggroup.com/schemas/regions/";
const NS_ST_DIM: &str = "http://ns.adobe.com/xap/1.0/sType/Dimensions#";
const NS_ST_AREA: &str = "http://ns.adobe.com/xmp/sType/Area#";

/// Why XMP could not be imported.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum XmpError {
    /// The document is larger than [`MAX_XMP_BYTES`].
    #[error("XMP document is larger than {MAX_XMP_BYTES} bytes")]
    TooLarge,
    /// The bytes are not UTF-8 (UTF-16 sidecars are not supported).
    #[error("XMP document is not UTF-8")]
    UnsupportedEncoding,
    /// The XML is not well-formed.
    #[error("XMP document is not well-formed: {0}")]
    Malformed(String),
    /// Elements are nested deeper than [`MAX_DEPTH`] levels.
    #[error("XMP document is nested too deeply")]
    TooDeep,
    /// Well-formed XML, but no `rdf:RDF` metadata inside.
    #[error("no XMP metadata found")]
    NotXmp,
}

/// What a face region marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegionKind {
    /// A person's face.
    Face,
    /// A pet.
    Pet,
    /// The focus point.
    Focus,
    /// A bar code.
    BarCode,
    /// Any other `mwg-rs:Type` value, verbatim.
    Other(String),
}

impl RegionKind {
    fn parse(value: &str) -> Self {
        match value.trim() {
            "Face" => Self::Face,
            "Pet" => Self::Pet,
            "Focus" => Self::Focus,
            "BarCode" => Self::BarCode,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// A region box in normalised image coordinates, following MWG: `x`/`y` are the centre of the box
/// and everything is a fraction of the image's width or height (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizedBox {
    /// Centre, as a fraction of the width.
    pub x: f64,
    /// Centre, as a fraction of the height.
    pub y: f64,
    /// Width, as a fraction of the width.
    pub w: f64,
    /// Height, as a fraction of the height.
    pub h: f64,
}

impl NormalizedBox {
    /// Left edge, as a fraction of the width.
    #[must_use]
    pub fn left(&self) -> f64 {
        self.x - self.w / 2.0
    }

    /// Top edge, as a fraction of the height.
    #[must_use]
    pub fn top(&self) -> f64 {
        self.y - self.h / 2.0
    }
}

/// One `mwg-rs:RegionList` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceRegion {
    /// The label, when the writer recorded one (an unnamed detection has none).
    pub name: Option<String>,
    /// What the region marks.
    pub kind: RegionKind,
    /// Where it is.
    pub area: NormalizedBox,
}

/// Everything annotation-related one XMP packet carries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhotoAnnotations {
    /// `dc:description`: the `x-default` language alternative, else the first one.
    pub description: Option<String>,
    /// `dc:subject` keywords, in document order, without duplicates.
    pub tags: Vec<String>,
    /// `lr:hierarchicalSubject` paths, for example `People|Anna`, without duplicates.
    pub hierarchical_tags: Vec<String>,
    /// `mwg-rs:Regions` entries, in document order.
    pub face_regions: Vec<FaceRegion>,
    /// `Iptc4xmpExt:PersonInImage` names, without duplicates.
    pub persons: Vec<String>,
    /// `xmp:Rating`, 1 to 5 stars (`-1` "rejected" and `0` "unrated" are not kept).
    pub rating: Option<u8>,
}

impl PhotoAnnotations {
    /// Whether the packet carried none of the imported text fields (a rating alone does not make
    /// it count as imported).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.description.is_none()
            && self.tags.is_empty()
            && self.hierarchical_tags.is_empty()
            && self.face_regions.is_empty()
            && self.persons.is_empty()
    }
}

/// Parses a whole XMP document: a sidecar file, or an extracted packet.
///
/// # Errors
///
/// [`XmpError`] when the input is too large, not UTF-8, not well-formed, too deeply nested or has
/// no `rdf:RDF` content. A well-formed packet without annotations is an empty result, not an error.
pub fn parse_xmp(bytes: &[u8]) -> Result<PhotoAnnotations, XmpError> {
    if bytes.len() > MAX_XMP_BYTES {
        return Err(XmpError::TooLarge);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| XmpError::UnsupportedEncoding)?;
    let root = build_tree(text)?;
    let mut rdf = Vec::new();
    collect_rdf(&root, &mut rdf);
    if rdf.is_empty() {
        return Err(XmpError::NotXmp);
    }
    let descriptions: Vec<&Node> = rdf
        .iter()
        .flat_map(|rdf| rdf.children.iter())
        .filter(|node| node.is(NS_RDF, "Description"))
        .collect();
    Ok(extract(&descriptions))
}

/// Finds the XMP packet embedded in the leading bytes of an image (any container) and parses it.
/// `Ok(None)` when the image carries no packet.
///
/// # Errors
///
/// As [`parse_xmp`], for a packet that is present but unusable.
pub fn parse_embedded_xmp(image_bytes: &[u8]) -> Result<Option<PhotoAnnotations>, XmpError> {
    embedded_xmp_packet(image_bytes).map(parse_xmp).transpose()
}

// --- a small namespace-resolved element tree -------------------------------------------------

#[derive(Debug, Default)]
struct Attribute {
    ns: String,
    local: String,
    value: String,
}

#[derive(Debug, Default)]
struct Node {
    ns: String,
    local: String,
    attributes: Vec<Attribute>,
    children: Vec<Node>,
    text: String,
}

impl Node {
    fn is(&self, ns: &str, local: &str) -> bool {
        self.ns == ns && self.local == local
    }

    fn attribute(&self, ns: &str, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|attribute| attribute.ns == ns && attribute.local == local)
            .map(|attribute| attribute.value.as_str())
    }

    fn child(&self, ns: &str, local: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.is(ns, local))
    }

    /// The node that carries a structure's fields: a nested `rdf:Description` when there is one
    /// (the long form), the node itself for `rdf:parseType="Resource"` (the short form).
    fn body(&self) -> &Node {
        self.child(NS_RDF, "Description").unwrap_or(self)
    }
}

fn namespace_of(result: &ResolveResult<'_>) -> String {
    match result {
        ResolveResult::Bound(namespace) => namespace.as_ref().to_owned(),
        ResolveResult::Unbound | ResolveResult::Unknown(_) => String::new(),
    }
}

fn malformed(error: impl std::fmt::Display) -> XmpError {
    XmpError::Malformed(error.to_string())
}

fn make_node(
    reader: &NsReader<&[u8]>,
    start: &quick_xml::events::BytesStart<'_>,
    ns: String,
) -> Result<Node, XmpError> {
    let mut node = Node {
        ns,
        local: start.local_name().as_ref().to_owned(),
        ..Node::default()
    };
    for attribute in start.attributes() {
        let attribute = attribute.map_err(malformed)?;
        let key = attribute.key.as_ref();
        if key == "xmlns" || key.starts_with("xmlns:") {
            continue;
        }
        let (ns, local) = reader.resolver().resolve_attribute(attribute.key);
        let value = attribute
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(malformed)?
            .into_owned();
        node.attributes.push(Attribute {
            ns: namespace_of(&ns),
            local: local.as_ref().to_owned(),
            value,
        });
    }
    Ok(node)
}

fn build_tree(text: &str) -> Result<Node, XmpError> {
    let mut reader = NsReader::from_str(text);
    // The synthetic document node; its only child is the real root.
    let mut stack: Vec<Node> = vec![Node::default()];
    loop {
        let (resolved, event) = reader.read_resolved_event().map_err(malformed)?;
        let element_ns = namespace_of(&resolved);
        match event {
            Event::Start(start) => {
                stack.push(make_node(&reader, &start, element_ns)?);
                if stack.len() > MAX_DEPTH + 1 {
                    return Err(XmpError::TooDeep);
                }
            }
            Event::Empty(start) => {
                if stack.len() > MAX_DEPTH {
                    return Err(XmpError::TooDeep);
                }
                let node = make_node(&reader, &start, element_ns)?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                }
            }
            Event::End(_) => {
                if stack.len() > 1
                    && let Some(node) = stack.pop()
                    && let Some(parent) = stack.last_mut()
                {
                    parent.children.push(node);
                }
            }
            Event::Text(content) => {
                if let Some(top) = stack.last_mut() {
                    top.text
                        .push_str(&content.xml_content(quick_xml::XmlVersion::Implicit1_0));
                }
            }
            Event::CData(content) => {
                if let Some(top) = stack.last_mut() {
                    top.text
                        .push_str(&content.xml_content(quick_xml::XmlVersion::Implicit1_0));
                }
            }
            Event::GeneralRef(reference) => {
                if let Some(top) = stack.last_mut() {
                    let name: &str = &reference;
                    match name {
                        "amp" => top.text.push('&'),
                        "lt" => top.text.push('<'),
                        "gt" => top.text.push('>'),
                        "quot" => top.text.push('"'),
                        "apos" => top.text.push('\''),
                        _ => {
                            if let Some(ch) = reference.resolve_char_ref().map_err(malformed)? {
                                top.text.push(ch);
                            }
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err(XmpError::Malformed("unclosed element".to_owned()));
    }
    let mut document = stack.pop().unwrap_or_default();
    document
        .children
        .pop()
        .ok_or_else(|| XmpError::Malformed("no root element".to_owned()))
}

/// Collects every `rdf:RDF` element (it sits inside `x:xmpmeta`, or is the root of a bare
/// sidecar).
fn collect_rdf<'a>(node: &'a Node, found: &mut Vec<&'a Node>) {
    if node.is(NS_RDF, "RDF") {
        found.push(node);
        return;
    }
    for child in &node.children {
        collect_rdf(child, found);
    }
}

// --- property extraction ---------------------------------------------------------------------

/// The text of a (possibly language-alternative) property node: the `x-default` alternative, else
/// the first non-empty item, else the node's own text.
fn alternative_text(node: &Node) -> Option<String> {
    let container = [("Alt"), ("Bag"), ("Seq")]
        .iter()
        .find_map(|name| node.child(NS_RDF, name));
    match container {
        Some(container) => {
            let items: Vec<&Node> = container
                .children
                .iter()
                .filter(|item| item.is(NS_RDF, "li"))
                .collect();
            let preferred = items.iter().find(|item| {
                item.attribute(NS_XML, "lang")
                    .is_some_and(|lang| lang.eq_ignore_ascii_case("x-default"))
            });
            preferred
                .into_iter()
                .chain(items.iter())
                .map(|item| item.text.trim())
                .find(|text| !text.is_empty())
                .map(str::to_owned)
        }
        None => Some(node.text.trim().to_owned()).filter(|text| !text.is_empty()),
    }
}

/// A scalar field of `node`: an attribute, else a child element.
fn field(node: &Node, ns: &str, local: &str) -> Option<String> {
    node.attribute(ns, local)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| node.child(ns, local).and_then(alternative_text))
}

/// The items of a list property of `node` (`rdf:Bag`/`rdf:Seq`/`rdf:Alt`), or its single value.
fn list_items(node: &Node, ns: &str, local: &str) -> Vec<String> {
    let Some(property) = node.child(ns, local) else {
        return node
            .attribute(ns, local)
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .into_iter()
            .collect();
    };
    let container = ["Bag", "Seq", "Alt"]
        .iter()
        .find_map(|name| property.child(NS_RDF, name));
    match container {
        Some(container) => container
            .children
            .iter()
            .filter(|item| item.is(NS_RDF, "li"))
            .map(|item| item.text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .collect(),
        None => Some(property.text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .into_iter()
            .collect(),
    }
}

fn push_unique(target: &mut Vec<String>, values: Vec<String>) {
    for value in values {
        if !target.contains(&value) {
            target.push(value);
        }
    }
}

fn extract(descriptions: &[&Node]) -> PhotoAnnotations {
    let mut annotations = PhotoAnnotations::default();
    for description in descriptions {
        if annotations.description.is_none() {
            annotations.description = field(description, NS_DC, "description");
        }
        if annotations.rating.is_none() {
            annotations.rating = field(description, NS_XMP, "Rating")
                .and_then(|value| value.parse::<u8>().ok())
                .filter(|rating| (1..=5).contains(rating));
        }
        push_unique(
            &mut annotations.tags,
            list_items(description, NS_DC, "subject"),
        );
        push_unique(
            &mut annotations.hierarchical_tags,
            list_items(description, NS_LR, "hierarchicalSubject"),
        );
        push_unique(
            &mut annotations.persons,
            list_items(description, NS_IPTC_EXT, "PersonInImage"),
        );
        for regions in description
            .children
            .iter()
            .filter(|child| child.is(NS_MWG_RS, "Regions"))
        {
            read_regions(regions, &mut annotations.face_regions);
        }
    }
    annotations
}

fn read_regions(regions: &Node, out: &mut Vec<FaceRegion>) {
    let body = regions.body();
    let dimensions = body
        .child(NS_MWG_RS, "AppliedToDimensions")
        .map(Node::body)
        .and_then(|node| {
            let width = number(&field(node, NS_ST_DIM, "w")?)?;
            let height = number(&field(node, NS_ST_DIM, "h")?)?;
            (width > 0.0 && height > 0.0).then_some((width, height))
        });
    let Some(list) = body.child(NS_MWG_RS, "RegionList") else {
        return;
    };
    let Some(container) = ["Bag", "Seq", "Alt"]
        .iter()
        .find_map(|name| list.child(NS_RDF, name))
    else {
        return;
    };
    for item in container
        .children
        .iter()
        .filter(|item| item.is(NS_RDF, "li"))
        .take(MAX_REGIONS)
    {
        if out.len() >= MAX_REGIONS {
            return;
        }
        if let Some(region) = read_region(item.body(), dimensions) {
            out.push(region);
        }
    }
}

fn number(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

fn read_region(region: &Node, dimensions: Option<(f64, f64)>) -> Option<FaceRegion> {
    let area = region.child(NS_MWG_RS, "Area")?.body();
    let value = |name: &str| field(area, NS_ST_AREA, name).and_then(|text| number(&text));
    let (mut x, mut y, mut w, mut h) = (value("x")?, value("y")?, value("w")?, value("h")?);
    let unit = field(area, NS_ST_AREA, "unit").unwrap_or_else(|| "normalized".to_owned());
    if unit.eq_ignore_ascii_case("pixel") {
        let (width, height) = dimensions?;
        x /= width;
        w /= width;
        y /= height;
        h /= height;
    } else if !unit.eq_ignore_ascii_case("normalized") {
        return None;
    }
    let inside = |v: f64| (0.0..=1.0).contains(&v);
    if !(inside(x) && inside(y) && w > 0.0 && h > 0.0 && w <= 1.0 && h <= 1.0) {
        return None;
    }
    Some(FaceRegion {
        name: field(region, NS_MWG_RS, "Name"),
        kind: field(region, NS_MWG_RS, "Type")
            .map_or(RegionKind::Face, |kind| RegionKind::parse(&kind)),
        area: NormalizedBox { x, y, w, h },
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Lightroom style: properties as child elements, regions in the long `rdf:Description` form.
    pub(crate) const LIGHTROOM: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:lr="http://ns.adobe.com/lightroom/1.0/"
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:mwg-rs="http://www.metadataworkinggroup.com/schemas/regions/"
    xmlns:stDim="http://ns.adobe.com/xap/1.0/sType/Dimensions#"
    xmlns:stArea="http://ns.adobe.com/xmp/sType/Area#"
    xmlns:Iptc4xmpExt="http://iptc.org/std/Iptc4xmpExt/2008-02-29/"
    xmp:Rating="3">
   <dc:description><rdf:Alt>
     <rdf:li xml:lang="nl-NL">Strand in Zeeland</rdf:li>
     <rdf:li xml:lang="x-default">Beach &amp; dunes at dusk</rdf:li>
   </rdf:Alt></dc:description>
   <dc:subject><rdf:Bag><rdf:li>beach</rdf:li><rdf:li>holiday</rdf:li><rdf:li>beach</rdf:li></rdf:Bag></dc:subject>
   <lr:hierarchicalSubject><rdf:Bag><rdf:li>Places|Zeeland</rdf:li><rdf:li>People|Anna</rdf:li></rdf:Bag></lr:hierarchicalSubject>
   <Iptc4xmpExt:PersonInImage><rdf:Bag><rdf:li>Anna</rdf:li></rdf:Bag></Iptc4xmpExt:PersonInImage>
   <mwg-rs:Regions rdf:parseType="Resource">
    <mwg-rs:AppliedToDimensions stDim:w="4000" stDim:h="3000" stDim:unit="pixel"/>
    <mwg-rs:RegionList><rdf:Bag>
     <rdf:li><rdf:Description mwg-rs:Name="Anna" mwg-rs:Type="Face">
       <mwg-rs:Area stArea:x="0.25" stArea:y="0.4" stArea:w="0.1" stArea:h="0.15" stArea:unit="normalized"/>
     </rdf:Description></rdf:li>
    </rdf:Bag></mwg-rs:RegionList>
   </mwg-rs:Regions>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

    /// digiKam style: everything as attributes on `rdf:li`/`rdf:Description`, pixel areas.
    pub(crate) const DIGIKAM: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:mwg-rs="http://www.metadataworkinggroup.com/schemas/regions/"
    xmlns:stDim="http://ns.adobe.com/xap/1.0/sType/Dimensions#"
    xmlns:stArea="http://ns.adobe.com/xmp/sType/Area#"
    xmlns:digiKam="http://www.digikam.org/ns/1.0/">
   <dc:subject><rdf:Seq><rdf:li>sunset</rdf:li></rdf:Seq></dc:subject>
   <mwg-rs:Regions><rdf:Description>
     <mwg-rs:AppliedToDimensions stDim:w="2000" stDim:h="1000" stDim:unit="pixel"/>
     <mwg-rs:RegionList><rdf:Bag>
       <rdf:li rdf:parseType="Resource" mwg-rs:Name="Bob" mwg-rs:Type="Face">
         <mwg-rs:Area stArea:x="1000" stArea:y="500" stArea:w="200" stArea:h="300" stArea:unit="pixel"/>
       </rdf:li>
       <rdf:li rdf:parseType="Resource" mwg-rs:Type="Face">
         <mwg-rs:Area stArea:x="0.9" stArea:y="0.9" stArea:w="0.1" stArea:h="0.1" stArea:unit="normalized"/>
       </rdf:li>
     </rdf:Bag></mwg-rs:RegionList>
   </rdf:Description></mwg-rs:Regions>
  </rdf:Description></rdf:RDF></x:xmpmeta>"#;

    /// darktable style: a bare description attribute, a different prefix for `dc`, area children.
    pub(crate) const DARKTABLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:purl="http://purl.org/dc/elements/1.1/"
   xmlns:darktable="http://darktable.sf.net/" darktable:xmp_version="5"
   purl:description="Plain attribute caption">
  <purl:subject><rdf:Bag><rdf:li>macro</rdf:li></rdf:Bag></purl:subject>
  <darktable:history><rdf:Seq><rdf:li darktable:operation="exposure"/></rdf:Seq></darktable:history>
 </rdf:Description></rdf:RDF></x:xmpmeta>"#;

    const AREA_AS_ELEMENTS: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description xmlns:mwg-rs="http://www.metadataworkinggroup.com/schemas/regions/"
   xmlns:stArea="http://ns.adobe.com/xmp/sType/Area#">
  <mwg-rs:Regions rdf:parseType="Resource"><mwg-rs:RegionList><rdf:Seq>
   <rdf:li rdf:parseType="Resource"><mwg-rs:Name>Carol</mwg-rs:Name><mwg-rs:Type>Pet</mwg-rs:Type>
    <mwg-rs:Area rdf:parseType="Resource"><stArea:x>0.5</stArea:x><stArea:y>0.5</stArea:y><stArea:w>0.2</stArea:w><stArea:h>0.2</stArea:h></mwg-rs:Area>
   </rdf:li></rdf:Seq></mwg-rs:RegionList></mwg-rs:Regions>
 </rdf:Description></rdf:RDF></x:xmpmeta>"#;

    #[test]
    fn rating_is_read_as_attribute_or_element_and_out_of_range_values_are_dropped() {
        let wrap = |body: &str| {
            format!(
                r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/"><rdf:Description {body}</rdf:Description></rdf:RDF></x:xmpmeta>"#
            )
        };
        let rating = |body: &str| parse_xmp(wrap(body).as_bytes()).expect("parse").rating;
        assert_eq!(
            parse_xmp(LIGHTROOM.as_bytes()).expect("parse").rating,
            Some(3)
        );
        assert_eq!(rating(r#"><xmp:Rating>5</xmp:Rating>"#), Some(5));
        assert_eq!(rating(r#"xmp:Rating="-1">"#), None);
        assert_eq!(rating(r#"xmp:Rating="0">"#), None);
        assert_eq!(rating(r#"xmp:Rating="9">"#), None);
    }

    #[test]
    fn lightroom_sidecar_gives_description_tags_persons_and_regions() {
        let parsed = parse_xmp(LIGHTROOM.as_bytes()).expect("lightroom xmp");

        assert_eq!(parsed.description.as_deref(), Some("Beach & dunes at dusk"));
        assert_eq!(parsed.tags, ["beach", "holiday"]);
        assert_eq!(parsed.hierarchical_tags, ["Places|Zeeland", "People|Anna"]);
        assert_eq!(parsed.persons, ["Anna"]);
        assert_eq!(parsed.face_regions.len(), 1);
        let region = &parsed.face_regions[0];
        assert_eq!(region.name.as_deref(), Some("Anna"));
        assert_eq!(region.kind, RegionKind::Face);
        assert_eq!(
            region.area,
            NormalizedBox {
                x: 0.25,
                y: 0.4,
                w: 0.1,
                h: 0.15
            }
        );
        assert!((region.area.left() - 0.2).abs() < 1e-9);
        assert!((region.area.top() - 0.325).abs() < 1e-9);
    }

    #[test]
    fn digikam_pixel_areas_are_normalised_and_unnamed_regions_are_kept() {
        let parsed = parse_xmp(DIGIKAM.as_bytes()).expect("digikam xmp");

        assert_eq!(parsed.tags, ["sunset"]);
        assert_eq!(parsed.description, None);
        assert_eq!(parsed.face_regions.len(), 2);
        assert_eq!(parsed.face_regions[0].name.as_deref(), Some("Bob"));
        assert_eq!(
            parsed.face_regions[0].area,
            NormalizedBox {
                x: 0.5,
                y: 0.5,
                w: 0.1,
                h: 0.3
            }
        );
        assert_eq!(parsed.face_regions[1].name, None);
    }

    #[test]
    fn darktable_attribute_description_and_unusual_prefixes_work() {
        let parsed = parse_xmp(DARKTABLE.as_bytes()).expect("darktable xmp");

        assert_eq!(
            parsed.description.as_deref(),
            Some("Plain attribute caption")
        );
        assert_eq!(parsed.tags, ["macro"]);
        assert!(parsed.face_regions.is_empty());
    }

    #[test]
    fn region_fields_written_as_child_elements_and_other_types_are_read() {
        let parsed = parse_xmp(AREA_AS_ELEMENTS.as_bytes()).expect("xmp");

        assert_eq!(parsed.face_regions.len(), 1);
        assert_eq!(parsed.face_regions[0].name.as_deref(), Some("Carol"));
        assert_eq!(parsed.face_regions[0].kind, RegionKind::Pet);
    }

    #[test]
    fn a_description_without_x_default_falls_back_to_the_first_alternative() {
        let xmp = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
          <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:description><rdf:Alt>
            <rdf:li xml:lang="de">Erste</rdf:li><rdf:li xml:lang="fr">Seconde</rdf:li></rdf:Alt></dc:description>
          </rdf:Description></rdf:RDF></x:xmpmeta>"#;

        assert_eq!(
            parse_xmp(xmp.as_bytes()).unwrap().description.as_deref(),
            Some("Erste")
        );
    }

    #[test]
    fn several_rdf_descriptions_are_merged() {
        let xmp = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
          <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:subject><rdf:Bag><rdf:li>a</rdf:li></rdf:Bag></dc:subject></rdf:Description>
          <rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:subject><rdf:Bag><rdf:li>b</rdf:li><rdf:li>a</rdf:li></rdf:Bag></dc:subject></rdf:Description>
          </rdf:RDF></x:xmpmeta>"#;

        assert_eq!(parse_xmp(xmp.as_bytes()).unwrap().tags, ["a", "b"]);
    }

    #[test]
    fn invalid_regions_are_skipped_not_fatal() {
        let xmp = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
         <rdf:Description xmlns:mwg-rs="http://www.metadataworkinggroup.com/schemas/regions/" xmlns:stArea="http://ns.adobe.com/xmp/sType/Area#">
          <mwg-rs:Regions rdf:parseType="Resource"><mwg-rs:RegionList><rdf:Bag>
           <rdf:li rdf:parseType="Resource" mwg-rs:Name="Off"><mwg-rs:Area stArea:x="3" stArea:y="0.5" stArea:w="0.1" stArea:h="0.1" stArea:unit="normalized"/></rdf:li>
           <rdf:li rdf:parseType="Resource" mwg-rs:Name="Pixels without size"><mwg-rs:Area stArea:x="3" stArea:y="5" stArea:w="1" stArea:h="1" stArea:unit="pixel"/></rdf:li>
           <rdf:li rdf:parseType="Resource" mwg-rs:Name="NaN"><mwg-rs:Area stArea:x="x" stArea:y="0.5" stArea:w="0.1" stArea:h="0.1"/></rdf:li>
           <rdf:li rdf:parseType="Resource" mwg-rs:Name="Ok"><mwg-rs:Area stArea:x="0.5" stArea:y="0.5" stArea:w="0.1" stArea:h="0.1"/></rdf:li>
          </rdf:Bag></mwg-rs:RegionList></mwg-rs:Regions></rdf:Description></rdf:RDF></x:xmpmeta>"#;

        let parsed = parse_xmp(xmp.as_bytes()).unwrap();

        assert_eq!(parsed.face_regions.len(), 1);
        assert_eq!(parsed.face_regions[0].name.as_deref(), Some("Ok"));
    }

    #[test]
    fn a_packet_without_annotations_is_empty_not_an_error() {
        let xmp = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
          <rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="5"/></rdf:RDF></x:xmpmeta>"#;

        assert!(parse_xmp(xmp.as_bytes()).unwrap().is_empty());
    }

    #[test]
    fn a_utf8_byte_order_mark_is_ignored() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(DARKTABLE.as_bytes());

        assert_eq!(parse_xmp(&bytes).unwrap().tags, ["macro"]);
    }

    #[test]
    fn malformed_and_hostile_input_is_a_typed_error() {
        assert!(matches!(
            parse_xmp(b"<x:xmpmeta><rdf:RDF>"),
            Err(XmpError::Malformed(_))
        ));
        assert!(matches!(parse_xmp(b"<a></b>"), Err(XmpError::Malformed(_))));
        assert!(matches!(parse_xmp(b""), Err(XmpError::Malformed(_))));
        assert_eq!(parse_xmp(b"<html><body/></html>"), Err(XmpError::NotXmp));
        assert_eq!(
            parse_xmp(&[0xFF, 0xFE, b'<']),
            Err(XmpError::UnsupportedEncoding)
        );
        assert_eq!(
            parse_xmp(&vec![b' '; MAX_XMP_BYTES + 1]),
            Err(XmpError::TooLarge)
        );
        let deep = format!("{}{}", "<a>".repeat(200), "</a>".repeat(200));
        assert_eq!(parse_xmp(deep.as_bytes()), Err(XmpError::TooDeep));
    }

    #[test]
    fn embedded_xmp_is_found_in_image_bytes() {
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x10];
        bytes.extend_from_slice(DARKTABLE.as_bytes());
        bytes.extend_from_slice(&[0xFF, 0xD9]);

        let parsed = parse_embedded_xmp(&bytes).unwrap().expect("packet");
        assert_eq!(parsed.tags, ["macro"]);
        assert_eq!(parse_embedded_xmp(&[0xFF, 0xD8, 0xFF, 0xD9]), Ok(None));
    }
}
