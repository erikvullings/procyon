//! Rating, colour label and pick flag in XMP (task 0518): the properties a culling pass changes.
//!
//! Unlike [`crate::merge_xmp`], which only adds what is missing, this writer replaces the values
//! of exactly four properties and leaves every other byte as it was: an existing value is changed
//! where it is (attribute or element form), extra occurrences are removed with their removal
//! request, and a missing property is added to the first `rdf:Description`. A document that cannot
//! be parsed is an error and is never replaced.

use std::collections::BTreeMap;
use std::ops::Range;

use quick_xml::NsReader;
use quick_xml::events::Event;

use crate::image_edit::{ImageEditError, rewrite_jpeg_xmp_packet};
use crate::image_tags::{detect_format, embedded_xmp_packet};
use crate::xmp_import::{MAX_XMP_BYTES, XmpError, parse_xmp};
use crate::xmp_write::{
    Prefixes, XmpWriteError, declarations, escape, flatten, namespace_of, new_description,
    new_document, prefix_of, qname_of, qualify,
};

const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NS_XMP: &str = "http://ns.adobe.com/xap/1.0/";
const NS_XMP_DM: &str = "http://ns.adobe.com/xmp/1.0/DynamicMedia/";

/// A property culling reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CullingProperty {
    /// `xmp:Rating`: stars 0 to 5, or -1 for a rejected photo.
    Rating,
    /// `xmp:Label`: the colour label.
    Label,
    /// `xmpDM:pick`: 1 picked, -1 rejected.
    Pick,
    /// `xmpDM:good`: whether the shot is a keeper.
    Good,
}

impl CullingProperty {
    /// Every property, in a stable order.
    pub const ALL: [Self; 4] = [Self::Rating, Self::Label, Self::Pick, Self::Good];

    /// Stable name (used in persisted undo evidence).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rating => "Rating",
            Self::Label => "Label",
            Self::Pick => "pick",
            Self::Good => "good",
        }
    }

    /// The property a [`Self::name`] stands for.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|property| property.name() == name)
    }

    const fn namespace(self) -> &'static str {
        match self {
            Self::Rating | Self::Label => NS_XMP,
            Self::Pick | Self::Good => NS_XMP_DM,
        }
    }

    const fn preferred_prefix(self) -> &'static str {
        match self {
            Self::Rating | Self::Label => "xmp",
            Self::Pick | Self::Good => "xmpDM",
        }
    }

    fn of(namespace: &str, local: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|property| property.namespace() == namespace && property.name() == local)
    }
}

/// The values a document holds; a property that is absent has no entry.
pub type CullingValues = BTreeMap<CullingProperty, String>;

/// The values to store; `None` removes the property.
pub type CullingEdit = BTreeMap<CullingProperty, Option<String>>;

/// Where one occurrence of a property is.
#[derive(Debug)]
struct Occurrence {
    property: CullingProperty,
    value: String,
    /// What a replacement value overwrites.
    value_range: Range<usize>,
    /// What removing the property deletes.
    whole: Range<usize>,
    /// For a self-closed element (`<xmp:Label/>`): its name, needed to open it.
    self_closed: Option<String>,
}

#[derive(Debug)]
enum Insertion {
    /// Before the `</rdf:Description>` of the first description.
    Content(usize),
    /// The first description is `<... />`.
    SelfClosed {
        slash_at: usize,
        end: usize,
        qname: String,
    },
    /// No description yet: add one before this offset.
    NewDescription(usize),
    /// `<rdf:RDF/>`.
    EmptyRdf {
        slash_at: usize,
        end: usize,
        qname: String,
    },
}

#[derive(Debug)]
struct Scan {
    occurrences: Vec<Occurrence>,
    insertion: Insertion,
    scope: Vec<(String, String)>,
    rdf_prefix: String,
}

/// The attributes of a start tag as `(name, value range, whole range including leading blanks)`,
/// relative to the tag.
fn attribute_spans(tag: &str) -> Vec<(&str, Range<usize>, Range<usize>)> {
    let bytes = tag.as_bytes();
    let blank = |b: u8| b.is_ascii_whitespace();
    let mut at = 1;
    while at < bytes.len() && !blank(bytes[at]) && !matches!(bytes[at], b'/' | b'>') {
        at += 1;
    }
    let mut spans = Vec::new();
    loop {
        let start = at;
        while at < bytes.len() && blank(bytes[at]) {
            at += 1;
        }
        if at >= bytes.len() || matches!(bytes[at], b'/' | b'>') {
            return spans;
        }
        let name_start = at;
        while at < bytes.len() && !blank(bytes[at]) && bytes[at] != b'=' {
            at += 1;
        }
        let name = &tag[name_start..at];
        while at < bytes.len() && (blank(bytes[at]) || bytes[at] == b'=') {
            at += 1;
        }
        let Some(&quote) = bytes.get(at).filter(|b| matches!(**b, b'"' | b'\'')) else {
            return spans;
        };
        let value_start = at + 1;
        let Some(length) = bytes[value_start..].iter().position(|b| *b == quote) else {
            return spans;
        };
        at = value_start + length + 1;
        spans.push((name, value_start..value_start + length, start..at));
    }
}

/// Widens an element's range over the blanks that indented it.
fn with_indentation(text: &str, range: Range<usize>) -> Range<usize> {
    let before = text[..range.start].trim_end_matches([' ', '\t']);
    let start = before.strip_suffix('\n').map_or(range.start, |rest| {
        rest.strip_suffix('\r').unwrap_or(rest).len()
    });
    start..range.end
}

#[allow(clippy::too_many_lines)]
fn scan(text: &str) -> Result<Scan, XmpError> {
    let malformed = |error: &dyn std::fmt::Display| XmpError::Malformed(error.to_string());
    let mut reader = NsReader::from_str(text);
    let mut scopes: Vec<Vec<(String, String)>> = Vec::new();
    let mut occurrences = Vec::new();
    let mut rdf_depth: Option<usize> = None;
    let mut rdf_prefix = String::from("rdf");
    let mut rdf_scope = Vec::new();
    let mut rdf_empty = None;
    let mut rdf_close = None;
    let mut first: Option<(Insertion, Vec<(String, String)>)> = None;
    let mut first_open: Option<(usize, Vec<(String, String)>)> = None;
    // An element property being read: (property, start of the element, end of its start tag,
    // depth, text).
    let mut open: Option<(CullingProperty, usize, usize, usize, String)> = None;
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
                    let tag = &text[before..after];
                    let spans = attribute_spans(tag);
                    for attribute in start.attributes() {
                        let attribute = attribute.map_err(|e| malformed(&e))?;
                        let key: &str = attribute.key.as_ref();
                        if key == "xmlns" || key.starts_with("xmlns:") {
                            continue;
                        }
                        let (ans, alocal) = reader.resolver().resolve_attribute(attribute.key);
                        let Some(property) =
                            CullingProperty::of(&namespace_of(&ans), alocal.as_ref())
                        else {
                            continue;
                        };
                        let value = attribute
                            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .map_err(|e| malformed(&e))?
                            .into_owned();
                        let Some((_, value_range, whole)) =
                            spans.iter().find(|(name, _, _)| *name == key)
                        else {
                            return Err(XmpError::Malformed("unreadable attribute".into()));
                        };
                        occurrences.push(Occurrence {
                            property,
                            value: value.trim().to_owned(),
                            value_range: before + value_range.start..before + value_range.end,
                            whole: before + whole.start..before + whole.end,
                            self_closed: None,
                        });
                    }
                    if first.is_none() && first_open.is_none() {
                        let scope = flatten(&scopes, &own);
                        if is_empty {
                            first = Some((
                                Insertion::SelfClosed {
                                    slash_at: after.saturating_sub(2),
                                    end: after,
                                    qname: qname_of(&start),
                                },
                                scope,
                            ));
                        } else {
                            first_open = Some((depth, scope));
                        }
                    }
                }
                if in_description && let Some(property) = CullingProperty::of(&ns, &local) {
                    if is_empty {
                        occurrences.push(Occurrence {
                            property,
                            value: String::new(),
                            value_range: after.saturating_sub(2)..after,
                            whole: with_indentation(text, before..after),
                            self_closed: Some(qname_of(&start)),
                        });
                    } else {
                        open = Some((property, before, after, depth, String::new()));
                    }
                }
                if !is_empty {
                    scopes.push(own);
                }
            }
            Event::Text(content) => {
                if let Some((.., value)) = open.as_mut() {
                    value.push_str(&content.xml_content(quick_xml::XmlVersion::Implicit1_0));
                }
            }
            Event::End(_) => {
                scopes.pop();
                let depth = scopes.len();
                if let Some((property, start, content, at, value)) = open.take() {
                    if at == depth {
                        occurrences.push(Occurrence {
                            property,
                            value: value.trim().to_owned(),
                            value_range: content..before,
                            whole: with_indentation(text, start..after),
                            self_closed: None,
                        });
                    } else {
                        open = Some((property, start, content, at, value));
                    }
                }
                if first.is_none()
                    && let Some((open_depth, _)) = &first_open
                    && *open_depth == depth
                    && let Some((_, scope)) = first_open.take()
                {
                    first = Some((Insertion::Content(before), scope));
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
    let (insertion, scope) = match (first, rdf_empty, rdf_close) {
        (Some(found), _, _) => found,
        (None, Some((slash_at, end, qname)), _) => (
            Insertion::EmptyRdf {
                slash_at,
                end,
                qname,
            },
            rdf_scope,
        ),
        (None, None, Some(at)) => (Insertion::NewDescription(at), rdf_scope),
        (None, None, None) => return Err(XmpError::NotXmp),
    };
    Ok(Scan {
        occurrences,
        insertion,
        scope,
        rdf_prefix,
    })
}

fn body_of(document: &[u8]) -> Result<(usize, &str), XmpError> {
    if document.len() > MAX_XMP_BYTES {
        return Err(XmpError::TooLarge);
    }
    let bom = if document.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    let text = std::str::from_utf8(&document[bom..]).map_err(|_| XmpError::UnsupportedEncoding)?;
    parse_xmp(document)?;
    Ok((bom, text))
}

/// The culling values of one XMP document; the first occurrence of a property wins.
///
/// # Errors
///
/// [`XmpError`] for a document that is not usable XMP.
pub fn read_culling_xmp(document: &[u8]) -> Result<CullingValues, XmpError> {
    let (_, text) = body_of(document)?;
    let mut values = CullingValues::new();
    for occurrence in scan(text)?.occurrences {
        values
            .entry(occurrence.property)
            .or_insert(occurrence.value);
    }
    Ok(values)
}

/// The culling values of the XMP packet embedded in the leading bytes of an image; empty when it
/// carries none.
///
/// # Errors
///
/// [`XmpError`] for a packet that is present but unusable.
pub fn read_embedded_culling(image: &[u8]) -> Result<CullingValues, XmpError> {
    embedded_xmp_packet(image).map_or_else(|| Ok(CullingValues::new()), read_culling_xmp)
}

/// Applies `edit` to an XMP document, or to a new one when there is none. `None` when the
/// document already says what the edit asks, so nothing needs to be written.
///
/// # Errors
///
/// [`XmpWriteError`] for an existing document that is unusable, or a result that is too large or
/// does not read back as requested.
pub fn write_culling_xmp(
    existing: Option<&[u8]>,
    edit: &CullingEdit,
) -> Result<Option<Vec<u8>>, XmpWriteError> {
    let original = existing.map_or_else(|| new_document().into_bytes(), <[u8]>::to_vec);
    let (bom, text) = body_of(&original)?;
    let found = scan(text)?;
    let mut splices: Vec<(Range<usize>, String)> = Vec::new();
    let mut added = String::new();
    for (&property, wanted) in edit {
        let mut occurrences = found.occurrences.iter().filter(|o| o.property == property);
        match wanted {
            None => splices.extend(occurrences.map(|o| (o.whole.clone(), String::new()))),
            Some(value) => match occurrences.next() {
                Some(first) => {
                    if first.value != *value {
                        let replacement = match &first.self_closed {
                            Some(qname) => format!(">{}</{qname}>", escape(value)),
                            None => escape(value),
                        };
                        splices.push((first.value_range.clone(), replacement));
                    }
                    // Later occurrences must not contradict the new value.
                    splices.extend(
                        occurrences
                            .filter(|o| o.value != *value)
                            .map(|o| (o.whole.clone(), String::new())),
                    );
                }
                None => {
                    let mut prefixes = Prefixes::new(&found.scope);
                    let prefix = prefixes.of(property.namespace(), property.preferred_prefix());
                    let name = qualify(&prefix, property.name());
                    added.push_str(&format!(
                        "<{name}{}>{}</{name}>\n",
                        prefixes.declarations(),
                        escape(value)
                    ));
                }
            },
        }
    }
    if !added.is_empty() {
        splices.push(match &found.insertion {
            Insertion::Content(at) => (*at..*at, added),
            Insertion::SelfClosed {
                slash_at,
                end,
                qname,
            } => (*slash_at..*end, format!(">{added}</{qname}>")),
            Insertion::NewDescription(at) => (*at..*at, new_description(&added, &found.rdf_prefix)),
            Insertion::EmptyRdf {
                slash_at,
                end,
                qname,
            } => (
                *slash_at..*end,
                format!(">{}</{qname}>", new_description(&added, &found.rdf_prefix)),
            ),
        });
    }
    if splices.is_empty() {
        return Ok(None);
    }
    // Back to front, so earlier offsets stay valid. An insertion at the point where a removal
    // ends is applied before it.
    splices.sort_by_key(|splice| std::cmp::Reverse((splice.0.start, splice.0.end)));
    let mut out = text.to_owned();
    for (range, replacement) in splices {
        out.replace_range(range, &replacement);
    }
    let mut bytes = original[..bom].to_vec();
    bytes.extend_from_slice(out.as_bytes());
    if bytes.len() > MAX_XMP_BYTES {
        return Err(XmpWriteError::TooLarge);
    }
    let written =
        read_culling_xmp(&bytes).map_err(|error| XmpWriteError::Invalid(error.to_string()))?;
    let agrees = edit
        .iter()
        .all(|(property, wanted)| written.get(property) == wanted.as_ref());
    if !agrees {
        return Err(XmpWriteError::Invalid(
            "the written values did not read back".into(),
        ));
    }
    Ok(Some(bytes))
}

/// Applies `edit` to the XMP packet of a JPEG; the pixels and every other segment are kept byte
/// for byte. `None` when nothing needs to change.
///
/// # Errors
///
/// [`ImageEditError`] for anything but JPEG, a damaged file, or a packet that cannot be rewritten
/// safely or would not fit the 64 KiB segment.
pub fn write_culling_jpeg(
    bytes: &[u8],
    edit: &CullingEdit,
) -> Result<Option<Vec<u8>>, ImageEditError> {
    if detect_format(bytes) != Some("JPEG") {
        return Err(ImageEditError::UnsupportedFormat);
    }
    let mut changed = false;
    let written = rewrite_jpeg_xmp_packet(bytes, |document| {
        // Nothing to remove from a file without a packet: none is created for that.
        if document.is_none() && edit.values().all(Option::is_none) {
            return Ok(None);
        }
        let replacement = write_culling_xmp(document, edit)
            .map_err(|error| ImageEditError::Malformed(error.to_string()))?;
        changed = replacement.is_some();
        Ok(replacement)
    })?;
    Ok(changed.then_some(written))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHTROOM: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    xmp:Rating="2"
    crs:Exposure2012="+0.35">
   <xmp:Label>Red</xmp:Label>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    fn edit(entries: &[(CullingProperty, Option<&str>)]) -> CullingEdit {
        entries
            .iter()
            .map(|(property, value)| (*property, value.map(str::to_owned)))
            .collect()
    }

    fn written(existing: Option<&str>, change: &CullingEdit) -> String {
        let bytes = write_culling_xmp(existing.map(str::as_bytes), change)
            .expect("write")
            .expect("changed");
        String::from_utf8(bytes).expect("utf-8")
    }

    #[test]
    fn replaces_attribute_and_element_values_in_place_and_keeps_the_rest() {
        let out = written(
            Some(LIGHTROOM),
            &edit(&[
                (CullingProperty::Rating, Some("-1")),
                (CullingProperty::Label, Some("Green")),
            ]),
        );
        let expected = LIGHTROOM
            .replace("xmp:Rating=\"2\"", "xmp:Rating=\"-1\"")
            .replace(">Red<", ">Green<");
        assert_eq!(out, expected);
    }

    #[test]
    fn removes_properties_without_touching_others() {
        let out = written(
            Some(LIGHTROOM),
            &edit(&[
                (CullingProperty::Rating, None),
                (CullingProperty::Label, None),
            ]),
        );
        assert!(!out.contains("xmp:Rating"));
        assert!(!out.contains("Label"));
        assert!(out.contains("crs:Exposure2012=\"+0.35\""));
        assert!(read_culling_xmp(out.as_bytes()).expect("read").is_empty());
    }

    #[test]
    fn adds_missing_properties_with_their_namespaces() {
        let out = written(
            Some(LIGHTROOM),
            &edit(&[
                (CullingProperty::Pick, Some("1")),
                (CullingProperty::Good, Some("true")),
            ]),
        );
        let values = read_culling_xmp(out.as_bytes()).expect("read");
        assert_eq!(values[&CullingProperty::Pick], "1");
        assert_eq!(values[&CullingProperty::Good], "true");
        assert_eq!(values[&CullingProperty::Rating], "2");
        assert!(out.contains("http://ns.adobe.com/xmp/1.0/DynamicMedia/"));
    }

    #[test]
    fn creates_a_document_and_does_nothing_when_already_true() {
        let out = written(None, &edit(&[(CullingProperty::Rating, Some("5"))]));
        assert_eq!(
            read_culling_xmp(out.as_bytes()).expect("read")[&CullingProperty::Rating],
            "5"
        );
        assert_eq!(
            write_culling_xmp(
                Some(out.as_bytes()),
                &edit(&[(CullingProperty::Rating, Some("5"))])
            ),
            Ok(None)
        );
        assert_eq!(
            write_culling_xmp(None, &edit(&[(CullingProperty::Label, None)])),
            Ok(None)
        );
    }

    #[test]
    fn fills_self_closed_elements_and_descriptions() {
        let document = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/"><rdf:Description rdf:about=""/></rdf:RDF></x:xmpmeta>"#;
        let out = written(
            Some(document),
            &edit(&[(CullingProperty::Label, Some("Blue"))]),
        );
        assert_eq!(
            read_culling_xmp(out.as_bytes()).expect("read")[&CullingProperty::Label],
            "Blue"
        );
        let document = out.replace("<xmp:Label>Blue</xmp:Label>", "<xmp:Label/>");
        let out = written(
            Some(&document),
            &edit(&[(CullingProperty::Label, Some("Red"))]),
        );
        assert!(out.contains("<xmp:Label>Red</xmp:Label>"), "{out}");
    }

    #[test]
    fn never_replaces_a_broken_document() {
        for broken in ["not xml", "<x:xmpmeta>"] {
            assert!(
                write_culling_xmp(
                    Some(broken.as_bytes()),
                    &edit(&[(CullingProperty::Rating, Some("1"))])
                )
                .is_err()
            );
        }
    }

    #[test]
    fn writes_a_jpeg_packet_and_keeps_the_picture() {
        let mut jpeg = Vec::new();
        image::DynamicImage::new_rgb8(8, 8)
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .expect("encode");
        let change = edit(&[
            (CullingProperty::Rating, Some("4")),
            (CullingProperty::Label, Some("Yellow")),
        ]);
        let out = write_culling_jpeg(&jpeg, &change)
            .expect("write")
            .expect("changed");
        let values = read_embedded_culling(&out).expect("read");
        assert_eq!(values[&CullingProperty::Rating], "4");
        assert_eq!(values[&CullingProperty::Label], "Yellow");
        let scan_start = |bytes: &[u8]| {
            let at = bytes
                .windows(2)
                .position(|w| w == [0xFF, 0xDA])
                .expect("scan");
            bytes[at..].to_vec()
        };
        assert_eq!(scan_start(&jpeg), scan_start(&out));
        assert_eq!(write_culling_jpeg(&out, &change).expect("again"), None);
        assert_eq!(
            write_culling_jpeg(&jpeg, &edit(&[(CullingProperty::Rating, None)])).expect("clear"),
            None
        );
    }

    /// A JPEG whose XMP segment holds `document` as is.
    fn jpeg_with_segment(document: &str) -> Vec<u8> {
        let mut jpeg = Vec::new();
        image::DynamicImage::new_rgb8(8, 8)
            .write_to(
                &mut std::io::Cursor::new(&mut jpeg),
                image::ImageFormat::Jpeg,
            )
            .expect("encode");
        let mut payload = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
        payload.extend_from_slice(document.as_bytes());
        let mut out = jpeg[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(
            &u16::try_from(payload.len() + 2)
                .expect("length")
                .to_be_bytes(),
        );
        out.extend_from_slice(&payload);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    const BARE: &str = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="2"><dc:subject><rdf:Bag><rdf:li>keep-me</rdf:li></rdf:Bag></dc:subject></rdf:Description></rdf:RDF>"#;

    fn unwrapped_packets() -> [String; 3] {
        [
            BARE.to_owned(),
            format!(r#"<x:xapmeta xmlns:x="adobe:ns:meta/">{BARE}</x:xapmeta>"#),
            format!(
                "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n{BARE}\n<?xpacket end=\"w\"?>"
            ),
        ]
    }

    #[test]
    fn a_packet_without_an_xmpmeta_wrapper_is_read_and_rewritten_not_replaced() {
        for packet in unwrapped_packets() {
            let jpeg = jpeg_with_segment(&packet);
            assert_eq!(
                read_embedded_culling(&jpeg).expect("read")[&CullingProperty::Rating],
                "2"
            );
            let out = write_culling_jpeg(&jpeg, &edit(&[(CullingProperty::Rating, Some("5"))]))
                .expect("write")
                .expect("changed");
            assert!(out.windows(7).any(|w| w == b"keep-me"), "{packet}");
            assert_eq!(
                read_embedded_culling(&out).expect("read")[&CullingProperty::Rating],
                "5"
            );
        }
    }

    #[test]
    fn an_unusable_existing_segment_is_an_error_not_a_blank() {
        for packet in ["", "<?xpacket begin=\"\"?><?xpacket end=\"w\"?>", "<a/>"] {
            let jpeg = jpeg_with_segment(packet);
            assert!(
                write_culling_jpeg(&jpeg, &edit(&[(CullingProperty::Rating, Some("5"))])).is_err(),
                "{packet}"
            );
        }
    }

    #[test]
    fn merging_annotations_keeps_an_unwrapped_packet() {
        for packet in unwrapped_packets() {
            let additions = crate::XmpAdditions {
                description: Some("new caption".into()),
                ..Default::default()
            };
            let (out, _) =
                crate::merge_jpeg_xmp(&jpeg_with_segment(&packet), &additions).expect("merge");
            assert!(out.windows(7).any(|w| w == b"keep-me"), "{packet}");
            assert!(out.windows(11).any(|w| w == b"new caption"), "{packet}");
        }
    }

    #[test]
    fn editing_fields_keeps_an_unwrapped_packet() {
        for packet in unwrapped_packets() {
            let change = crate::ImageEdit {
                title: crate::Change::Set("new title".into()),
                ..Default::default()
            };
            let out = crate::apply_image_edit(&jpeg_with_segment(&packet), &change).expect("edit");
            assert!(out.windows(7).any(|w| w == b"keep-me"), "{packet}");
            assert!(out.windows(9).any(|w| w == b"new title"), "{packet}");
        }
    }
}
