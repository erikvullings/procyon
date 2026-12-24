//! The conversion data model: media types, structural units, provenance,
//! warnings, omissions and typed outcomes.
//!
//! These types are the semantic representation, not a transport or preview
//! DTO. Nothing here is serialized to a client; task 0182 owns ingestion
//! wiring and any storage projection.

use crate::budget::BudgetKind;
use crate::facets::FacetValue;
use crate::text::SourceMap;
use serde::{Deserialize, Serialize};

/// Maximum visual records one PDF page may hand from the conversion child to its parent.
pub const MAX_VISUAL_RECORDS_PER_PAGE: usize = 512;
/// Encoded bytes retained for one visual attachment. Larger source images are re-encoded smaller.
pub const MAX_VISUAL_BYTES: usize = 4 * 1024 * 1024;
/// Largest source image body that is decoded and re-encoded to fit `MAX_VISUAL_BYTES`.
pub const MAX_VISUAL_SOURCE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum encoded bytes retained across all visual attachments of one document.
pub const MAX_TOTAL_VISUAL_BYTES: usize = 32 * 1024 * 1024;
/// Maximum decoded pixels accepted for one visual attachment.
pub const MAX_VISUAL_PIXELS: u64 = 40_000_000;

/// Name and revision of a versioned component (a converter or the chunker).
///
/// The revision is part of every chunk fingerprint: changing extraction or
/// chunking behaviour must invalidate previously derived vectors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ComponentVersion {
    /// Stable component name, for example `baseline`.
    pub name: &'static str,
    /// Monotonic revision of that component's behaviour.
    pub revision: u32,
}

impl ComponentVersion {
    /// Creates a version descriptor.
    #[must_use]
    pub const fn new(name: &'static str, revision: u32) -> Self {
        Self { name, revision }
    }
}

impl std::fmt::Display for ComponentVersion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}/{}", self.name, self.revision)
    }
}

/// A normalized media type: lowercase essence, parameters dropped.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MediaType(String);

impl MediaType {
    /// Parses a media type, keeping only the lowercase essence.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        let essence = value
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        Self(essence)
    }

    /// The `charset` parameter of `value`, if present.
    #[must_use]
    pub fn charset_of(value: &str) -> Option<String> {
        value.split(';').skip(1).find_map(|parameter| {
            let (name, argument) = parameter.split_once('=')?;
            (name.trim().eq_ignore_ascii_case("charset"))
                .then(|| argument.trim().trim_matches('"').to_owned())
        })
    }

    /// The normalized essence string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this media type is textual by its top-level type.
    #[must_use]
    pub fn is_text(&self) -> bool {
        self.0.starts_with("text/")
    }
}

impl std::fmt::Display for MediaType {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Trusted description of the content being converted.
///
/// There is deliberately no path or file name field: the converter must not be
/// able to leak one into embedding input, and a rename must not change any
/// derived content. An `extension` hint is accepted because it disambiguates
/// otherwise identical text bytes (Markdown versus source code), and it is
/// used only for dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DocumentMetadata {
    media_type: Option<MediaType>,
    charset: Option<String>,
    extension: Option<String>,
    language_hint: Option<String>,
    byte_length: Option<u64>,
    jsonl_origin: Option<JsonlOrigin>,
    jsonl_mapping: Option<JsonlFieldMapping>,
}

/// Type of a typed JSON Lines record facet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FacetType {
    /// A date parsed to Unix milliseconds.
    Date,
    /// An opaque string, such as a reference.
    Text,
    /// A numeric value suitable for ranges and thresholds.
    Number,
    /// A normalized string suitable for grouping.
    Category,
}

/// Which keys of a JSON Lines record carry which meaning.
///
/// Keys are field names; a dotted name (`channel.title`) reaches into a nested
/// object, unless the record has a top-level key spelled exactly that way. When
/// a mapping is given the converter indexes exactly these keys and never guesses
/// from alias tables.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct JsonlFieldMapping {
    /// Key holding the record title.
    pub title: Option<String>,
    /// Keys whose text forms the searchable body, in order.
    pub body: Vec<String>,
    /// Key naming where the record came from (channel, site, author).
    pub source: Option<String>,
    /// Key holding a reference back to the original (URL, id).
    pub reference: Option<String>,
    /// Key holding the publication date (text or Unix epoch).
    pub date: Option<String>,
    /// Further keys kept as `key: value` lines after the body.
    pub extra: Vec<String>,
    /// Additional keys stored as typed facets, never added to embedded text.
    pub facets: Vec<(String, FacetType)>,
    /// Keys stored with each record and shown beside its passages, but never indexed.
    pub keep: Vec<String>,
}

impl JsonlFieldMapping {
    /// Most keys one mapping may name.
    pub const MAX_KEYS: usize = 64;
    /// Longest key path accepted.
    pub const MAX_KEY_CHARS: usize = 256;

    /// Every key the mapping names.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.title
            .iter()
            .chain(self.source.iter())
            .chain(self.reference.iter())
            .chain(self.date.iter())
            .chain(self.body.iter())
            .chain(self.extra.iter())
            .chain(self.facets.iter().map(|(key, _)| key))
            .chain(self.keep.iter())
            .map(String::as_str)
    }

    /// Checks that the mapping is usable: bounded, with no blank key, and
    /// naming at least a title or a body key.
    ///
    /// # Errors
    ///
    /// Returns a description of the first problem found.
    pub fn validate(&self) -> Result<(), String> {
        if self.title.is_none() && self.body.is_empty() {
            return Err("a mapping needs a title key or at least one body key".to_owned());
        }
        let mut count = 0_usize;
        for key in self.keys() {
            count += 1;
            if key.trim().is_empty() {
                return Err("a mapped key is blank".to_owned());
            }
            if key.chars().count() > Self::MAX_KEY_CHARS {
                return Err("a mapped key is too long".to_owned());
            }
        }
        if count > Self::MAX_KEYS {
            return Err("a mapping names too many keys".to_owned());
        }

        let body_or_extra = |key: &str| {
            self.body
                .iter()
                .chain(&self.extra)
                .any(|candidate| candidate == key)
        };
        let facet_searchable = |key: &str| self.title.as_deref() == Some(key) || body_or_extra(key);
        let standard = [
            ("published_at", self.date.as_deref(), FacetType::Date),
            ("source", self.source.as_deref(), FacetType::Category),
            ("reference", self.reference.as_deref(), FacetType::Text),
        ];
        let mut custom_keys = std::collections::BTreeSet::new();
        for (key, _) in &self.facets {
            if key.bytes().any(|byte| byte.is_ascii_control()) {
                return Err("a facet key contains a control character".to_owned());
            }
            if !custom_keys.insert(key.as_str()) {
                return Err("a facet key is configured more than once".to_owned());
            }
            if facet_searchable(key) {
                return Err("a facet key cannot also be a title, body or extra key".to_owned());
            }
            let mut matching_output = None;
            for (output, source_key, _) in standard {
                if source_key == Some(key.as_str()) && matching_output.replace(output).is_some() {
                    return Err("a facet key has overlapping standard mappings".to_owned());
                }
            }
            if let Some(output) = matching_output {
                if matches!(key.as_str(), "published_at" | "source" | "reference") && output != key
                {
                    return Err("a custom facet key collides with a canonical facet".to_owned());
                }
                continue;
            }
            if standard
                .iter()
                .any(|(output, source_key, _)| *output == key.as_str() && source_key.is_some())
            {
                return Err("a custom facet key collides with a canonical facet".to_owned());
            }
        }
        Ok(())
    }
}

/// Where a JSON Lines window starts inside its complete source.
///
/// A very large file is converted as consecutive windows of whole lines. Each
/// window is converted on its own, so it must be told which line and byte of
/// the full source its first line is; record provenance is then absolute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonlOrigin {
    /// 1-based line number of the window's first line.
    pub line: u64,
    /// 0-based byte offset of the window's first byte in the full source.
    pub byte_offset: u64,
}

impl JsonlOrigin {
    /// The start of a complete source.
    pub const START: Self = Self {
        line: 1,
        byte_offset: 0,
    };
}

impl DocumentMetadata {
    /// Sets how the keys of a JSON Lines record are read.
    #[must_use]
    pub fn with_jsonl_mapping(mut self, mapping: JsonlFieldMapping) -> Self {
        self.jsonl_mapping = Some(mapping);
        self
    }

    /// The configured JSON Lines key mapping, if any.
    #[must_use]
    pub fn jsonl_mapping(&self) -> Option<&JsonlFieldMapping> {
        self.jsonl_mapping.as_ref()
    }

    /// Metadata with no hints at all; the format is then decided by sniffing.
    #[must_use]
    pub fn unknown() -> Self {
        Self::default()
    }

    /// Sets the declared media type. A `charset` parameter, if present, is
    /// retained separately and used when decoding text.
    #[must_use]
    pub fn with_media_type(mut self, value: &str) -> Self {
        self.charset = MediaType::charset_of(value).or(self.charset);
        self.media_type = Some(MediaType::parse(value));
        self
    }

    /// Sets the file extension hint, without a leading dot.
    #[must_use]
    pub fn with_extension(mut self, extension: &str) -> Self {
        let normalized = extension.trim_start_matches('.').to_ascii_lowercase();
        self.extension = (!normalized.is_empty()).then_some(normalized);
        self
    }

    /// Sets a language hint (BCP-47 or a bare language subtag).
    #[must_use]
    pub fn with_language_hint(mut self, language: &str) -> Self {
        let normalized = language.trim().to_ascii_lowercase();
        self.language_hint = (!normalized.is_empty()).then_some(normalized);
        self
    }

    /// Sets the known source length in bytes.
    #[must_use]
    pub fn with_byte_length(mut self, bytes: u64) -> Self {
        self.byte_length = Some(bytes);
        self
    }

    /// Declares that the content is a window of a larger JSON Lines source
    /// starting at `origin`. A `line` of zero is treated as the first line.
    #[must_use]
    pub fn with_jsonl_origin(mut self, line: u64, byte_offset: u64) -> Self {
        self.jsonl_origin = Some(JsonlOrigin {
            line: line.max(1),
            byte_offset,
        });
        self
    }

    /// The JSON Lines window origin, when the content is a window.
    #[must_use]
    pub fn jsonl_origin(&self) -> Option<JsonlOrigin> {
        self.jsonl_origin
    }

    /// The declared media type, if any.
    #[must_use]
    pub fn media_type(&self) -> Option<&MediaType> {
        self.media_type.as_ref()
    }

    /// The declared charset, if any.
    #[must_use]
    pub fn charset(&self) -> Option<&str> {
        self.charset.as_deref()
    }

    /// The extension hint, if any.
    #[must_use]
    pub fn extension(&self) -> Option<&str> {
        self.extension.as_deref()
    }

    /// The language hint, if any.
    #[must_use]
    pub fn language_hint(&self) -> Option<&str> {
        self.language_hint.as_deref()
    }

    /// The declared source length, if any.
    #[must_use]
    pub fn byte_length(&self) -> Option<u64> {
        self.byte_length
    }
}

/// Which baseline converter produced a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FormatKind {
    /// Plain text with no further structure.
    PlainText,
    /// Source code, chunked by line ranges and top-level symbols.
    SourceCode,
    /// CommonMark Markdown.
    Markdown,
    /// Bounded HTML.
    Html,
    /// EPUB package with manifest-declared HTML spine content.
    Epub,
    /// WordprocessingML (`.docx`).
    Docx,
    /// PresentationML (`.pptx`).
    Pptx,
    /// SpreadsheetML (`.xlsx`).
    Spreadsheet,
    /// Delimiter-separated values.
    Csv,
    /// PDF with an extractable text layer.
    Pdf,
    /// JSON Lines (NDJSON): one JSON object per line.
    Jsonl,
}

impl FormatKind {
    /// Stable identifier used in messages and tests.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PlainText => "plain-text",
            Self::SourceCode => "source-code",
            Self::Markdown => "markdown",
            Self::Html => "html",
            Self::Epub => "epub",
            Self::Docx => "docx",
            Self::Pptx => "pptx",
            Self::Spreadsheet => "spreadsheet",
            Self::Csv => "csv",
            Self::Pdf => "pdf",
            Self::Jsonl => "jsonl",
        }
    }
}

impl std::fmt::Display for FormatKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// What a structural unit represents inside its document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnitKind {
    /// A heading; also contributes to the section path of following units.
    Heading,
    /// A prose paragraph or free-standing text block.
    Paragraph,
    /// One item of a list.
    ListItem,
    /// A navigational entry, such as a PDF table-of-contents line.
    Navigation,
    /// A fenced or indented code block, or a run of source code.
    CodeBlock,
    /// A table, or a bounded band of spreadsheet rows.
    Table,
    /// A quotation.
    Quote,
}

/// A record value kept for display next to its passages, not indexed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetainedField {
    /// Key path the value was read from.
    pub key: String,
    /// The value as short text.
    pub value: String,
}

/// Where a unit came from, expressed only as precisely as the format allows.
///
/// There is no "page" variant for formats that have no pages: DOCX pagination
/// depends on a layout engine Procyon does not run, so DOCX units report a
/// block index rather than an invented page number.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Provenance {
    /// File-level media embedding; video evidence covers only sampled frames.
    Media {
        /// Presentation timestamps of the frames actually sampled from a video.
        #[serde(rename = "sampledTimestampsMs")]
        sampled_timestamps_ms: Vec<u64>,
    },
    /// Inclusive 1-based line range of a plain-text, Markdown or HTML source.
    TextLines {
        /// First line of the unit.
        start_line: u32,
        /// Last line of the unit.
        end_line: u32,
    },
    /// Inclusive 1-based line range of a source file, with the enclosing
    /// symbol name when one could be read directly from the text.
    CodeLines {
        /// First line of the unit.
        start_line: u32,
        /// Last line of the unit.
        end_line: u32,
        /// Symbol declared at the start of the unit, when recognizable.
        symbol: Option<String>,
    },
    /// A block of text on a 1-based PDF page.
    PdfBlock {
        /// 1-based page number.
        page_number: u32,
        /// 0-based index of the text block within the page.
        block_index: u32,
    },
    /// Reusable embedded JPEG evidence on a PDF page (not a rendered page).
    PdfImage {
        /// 1-based PDF page number.
        page_number: u32,
        /// 1-based image number on the page.
        image_index: u32,
    },
    /// A rendered PDF page raster, not an extracted image XObject.
    PdfPageRender {
        /// 1-based PDF page number.
        page_number: u32,
    },
    /// A shape's text on a 1-based slide.
    Slide {
        /// 1-based slide number in presentation order.
        slide_number: u32,
        /// 0-based index of the shape within the slide.
        shape_index: u32,
    },
    /// A rectangular range of spreadsheet cells, 0-based and inclusive.
    SpreadsheetRange {
        /// Sheet name, or the empty string for a single-sheet CSV.
        sheet: String,
        /// First row of the range.
        start_row: u32,
        /// First column of the range.
        start_column: u32,
        /// Last row of the range.
        end_row: u32,
        /// Last column of the range.
        end_column: u32,
    },
    /// A 0-based block index inside an OOXML word-processing part.
    DocxBlock {
        /// 0-based index in document body order.
        block_index: u32,
    },
    /// One record of a JSON Lines file, identified by where it starts in the
    /// source stream. Line numbers count every physical line, including the
    /// blank and malformed ones that produced no record.
    JsonlRecord {
        /// 1-based line number of the record.
        line: u64,
        /// 0-based byte offset of the first byte of that line in the source.
        byte_offset: u64,
        /// Mapped keys kept for display only (never embedded), in mapping order.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        retained: Vec<RetainedField>,
    },
    /// Inclusive 1-based line range in one EPUB spine item.
    EpubText {
        /// 0-based position of the resource in the declared EPUB spine.
        spine_index: u32,
        /// First line of the unit in the XHTML/HTML resource.
        start_line: u32,
        /// Last line of the unit in the XHTML/HTML resource.
        end_line: u32,
    },
}

/// Best-available origin of one visual attachment.
///
/// Package-relative resource names and filesystem paths are deliberately not
/// retained. The provenance identifies only the structural location needed to
/// explain the evidence to a user.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VisualProvenance {
    /// A PDF page without extractable text or retained image evidence.
    PdfPage {
        /// 1-based page number.
        page_number: u32,
    },
    /// An image XObject on a 1-based PDF page.
    PdfImage {
        /// 1-based page number.
        page_number: u32,
        /// 0-based image index on that page.
        image_index: u32,
    },
    /// A rasterized whole page, not an embedded image.
    PdfPageRender {
        /// 1-based page number.
        page_number: u32,
    },
    /// An image referenced from a DOCX body block.
    DocxImage {
        /// 0-based body block index.
        block_index: u32,
        /// 0-based image index within the block.
        image_index: u32,
    },
    /// An image referenced from a presentation slide.
    SlideImage {
        /// 1-based slide number.
        slide_number: u32,
        /// 0-based image index on the slide.
        image_index: u32,
    },
    /// An image referenced from a declared EPUB spine resource.
    EpubImage {
        /// 0-based position in the declared spine.
        spine_index: u32,
        /// 0-based image index in that resource.
        image_index: u32,
    },
    /// An image referenced from a spreadsheet worksheet drawing.
    SpreadsheetImage {
        /// 0-based worksheet position in workbook order.
        sheet_index: u32,
        /// 0-based image index for that worksheet.
        image_index: u32,
    },
}

/// One decoded, bounded raster attachment available as optional visual evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualAttachment {
    /// Stable content fingerprint. It intentionally excludes paths and names.
    pub id: String,
    /// Normalized raster media type.
    pub media_type: MediaType,
    /// Encoded PNG, JPEG, or WebP bytes.
    pub data: Vec<u8>,
    /// Decoded pixel width.
    pub width: u32,
    /// Decoded pixel height.
    pub height: u32,
    /// Structural origin within the document.
    pub provenance: VisualProvenance,
    /// Optional source-provided caption or alternative text.
    pub caption: Option<String>,
}

/// Why a candidate visual was not retained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualOmission {
    /// Structural origin, when it could be established safely.
    pub provenance: Option<VisualProvenance>,
    /// Human-readable bounded reason.
    pub detail: String,
}

/// The top-level boundary a unit belongs to.
///
/// The chunker never packs units from two different boundaries into one chunk:
/// a slide and the next slide, or two spreadsheet sheets, are separate
/// citations even when both are small.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TopLevelBoundary {
    /// The document as a whole (formats without a stronger boundary).
    Document,
    /// A 1-based PDF page.
    Page(u32),
    /// A 1-based slide.
    Slide(u32),
    /// A named spreadsheet sheet.
    Sheet(String),
    /// A top-level section, identified by its heading text.
    Section(String),
    /// A 0-based EPUB spine item.
    EpubSpine(u32),
}

/// One normalized piece of a converted document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuralUnit {
    /// 0-based position in document order.
    pub order: u32,
    /// What the unit represents.
    pub kind: UnitKind,
    /// Which converter produced it.
    pub format: FormatKind,
    /// Heading hierarchy above the unit, outermost first.
    pub section_path: Vec<String>,
    /// Sanitized, normalized text.
    pub text: String,
    /// Typed record facets, kept separate from searchable and embedded text.
    pub facets: Vec<(String, FacetValue)>,
    /// Where the text came from.
    pub provenance: Provenance,
    /// The top-level boundary the unit belongs to.
    pub boundary: TopLevelBoundary,
    /// Mapping from `text` offsets back to decoded-source offsets, where the
    /// format has a linear source text. Formats extracted from a package have
    /// an empty map.
    pub source_map: SourceMap,
    /// Whether the unit's text was truncated by the per-unit budget.
    pub truncated: bool,
    /// How many leading `section_path` elements are embedded with the text; `None` is all.
    /// The rest (a channel, a date, a URL) stays display metadata and out of the vectors.
    pub embedded_section_depth: Option<usize>,
}

/// A non-fatal observation about a conversion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversionWarning {
    /// Bytes did not decode cleanly in the chosen encoding.
    LossyDecoding {
        /// Encoding that was used.
        encoding: String,
    },
    /// Invisible or control characters were removed by sanitization.
    RemovedInvisibleCharacters {
        /// How many characters were removed.
        count: u32,
    },
    /// A unit contains instruction-shaped text. The text is retained verbatim
    /// as untrusted evidence and must not be rewritten.
    InstructionLikeText {
        /// Order of the unit containing the text.
        unit_order: u32,
        /// Normalized excerpt of the matched text.
        excerpt: String,
    },
    /// A web page's main content could not be told apart from its menus and other site chrome, so
    /// the whole page was read (without its navigation, header, footer and asides).
    MainContentNotFound,
    /// A feature of the source that the baseline converter does not read.
    UnsupportedFeature {
        /// What was not read.
        detail: String,
    },
    /// A configured JSON Lines facet could not be parsed; the count is per key.
    InvalidFacetValue {
        /// Canonical facet key or configured JSON key path.
        key: String,
        /// Number of invalid facet values or array elements for this key.
        count: u64,
    },
    /// A JSON Lines record was skipped; the rest of the file still converts.
    /// Only the first few skips are itemized; see
    /// [`ConversionWarning::SkippedRecords`] for the total.
    SkippedRecord {
        /// 1-based line number of the skipped record.
        line: u64,
        /// Why the record was skipped.
        reason: SkippedRecordReason,
    },
    /// Total number of JSON Lines records skipped, including those not
    /// itemized individually.
    SkippedRecords {
        /// How many lines were skipped.
        count: u64,
    },
    /// OCR configuration and aggregate recognition confidence disclosed by an
    /// advanced converter.
    OcrAssessment {
        /// Stable language selection used by the OCR model.
        language: String,
        /// Mean OCR confidence in basis points (`10_000` = 1.0), when the
        /// backend could measure it.
        mean_confidence_basis_points: Option<u16>,
    },
}

/// Why one JSON Lines record produced no searchable unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SkippedRecordReason {
    /// The line is not valid JSON.
    InvalidJson,
    /// The line is valid JSON but not an object.
    NotAnObject,
    /// The line is not valid UTF-8.
    InvalidUtf8,
    /// The line is longer than the converter reads into memory.
    LineTooLong,
    /// The object has no text worth indexing.
    NoTextFields,
}

/// Content that a bounded conversion deliberately left out.
///
/// Any non-empty list of omissions forces [`Completeness::Partial`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Omission {
    /// The unit budget was reached and later content was dropped.
    UnitLimit {
        /// The limit that was hit.
        limit: u32,
    },
    /// The total output budget was reached and later content was dropped.
    OutputCharLimit {
        /// The limit that was hit.
        limit: u64,
    },
    /// One unit's text was truncated.
    UnitTruncated {
        /// Order of the truncated unit.
        unit_order: u32,
        /// The per-unit character limit.
        limit: u32,
    },
    /// Some top-level items (pages, slides, sheets) were not converted.
    ItemsDropped {
        /// What kind of item was dropped, for example `page`.
        item: &'static str,
        /// How many were converted.
        converted: u32,
        /// How many the source contains.
        total: u32,
    },
    /// A part of the source could not be read, but the rest could.
    UnreadablePart {
        /// What could not be read.
        detail: String,
    },
}

/// Whether a converted document represents all of its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completeness {
    /// Everything the converter supports was extracted.
    Complete,
    /// Bounded output dropped or truncated content; see the omissions.
    Partial,
}

/// A successfully converted document.
///
/// Construct through [`ConvertedDocument::new`], which derives
/// [`Completeness`] from the omissions so partial output can never be reported
/// as complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertedDocument {
    converter: ComponentVersion,
    format: FormatKind,
    completeness: Completeness,
    units: Vec<StructuralUnit>,
    warnings: Vec<ConversionWarning>,
    omissions: Vec<Omission>,
    visuals: Vec<VisualAttachment>,
    visual_omissions: Vec<VisualOmission>,
}

impl ConvertedDocument {
    /// Builds a document, deriving completeness from `omissions`.
    #[must_use]
    pub fn new(
        converter: ComponentVersion,
        format: FormatKind,
        units: Vec<StructuralUnit>,
        warnings: Vec<ConversionWarning>,
        omissions: Vec<Omission>,
    ) -> Self {
        let completeness = if omissions.is_empty() {
            Completeness::Complete
        } else {
            Completeness::Partial
        };
        Self {
            converter,
            format,
            completeness,
            units,
            warnings,
            omissions,
            visuals: Vec::new(),
            visual_omissions: Vec::new(),
        }
    }

    /// Builds a document with optional visual evidence.
    #[must_use]
    pub fn new_with_visuals(
        converter: ComponentVersion,
        format: FormatKind,
        units: Vec<StructuralUnit>,
        warnings: Vec<ConversionWarning>,
        omissions: Vec<Omission>,
        visuals: Vec<VisualAttachment>,
        visual_omissions: Vec<VisualOmission>,
    ) -> Self {
        let mut document = Self::new(converter, format, units, warnings, omissions);
        document.visuals = visuals;
        document.visual_omissions = visual_omissions;
        document
    }

    /// The converter that produced this document.
    #[must_use]
    pub fn converter(&self) -> ComponentVersion {
        self.converter
    }

    /// The format the converter recognized.
    #[must_use]
    pub fn format(&self) -> FormatKind {
        self.format
    }

    /// Whether the document is complete or explicitly partial.
    #[must_use]
    pub fn completeness(&self) -> Completeness {
        self.completeness
    }

    /// Whether bounded output dropped content.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        matches!(self.completeness, Completeness::Partial)
    }

    /// The structural units, in document order.
    #[must_use]
    pub fn units(&self) -> &[StructuralUnit] {
        &self.units
    }

    /// Non-fatal observations.
    #[must_use]
    pub fn warnings(&self) -> &[ConversionWarning] {
        &self.warnings
    }

    /// Content that was deliberately left out.
    #[must_use]
    pub fn omissions(&self) -> &[Omission] {
        &self.omissions
    }

    /// Optional path-free visual evidence, in deterministic source order.
    #[must_use]
    pub fn visuals(&self) -> &[VisualAttachment] {
        &self.visuals
    }

    /// Candidate visuals that were explicitly excluded.
    #[must_use]
    pub fn visual_omissions(&self) -> &[VisualOmission] {
        &self.visual_omissions
    }

    pub(crate) fn replace_visual_evidence(
        &mut self,
        visuals: Vec<VisualAttachment>,
        omissions: Vec<VisualOmission>,
    ) {
        self.visuals = visuals;
        self.visual_omissions = omissions;
    }
}

/// Why a recognizable document was not converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// The source contained no bytes.
    EmptySource,
    /// The source was recognized but contained no extractable text.
    NoTextContent,
}

impl SkipReason {
    /// Stable identifier used in messages and tests.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EmptySource => "empty source",
            Self::NoTextContent => "no text content",
        }
    }
}

/// The typed result of one conversion attempt.
///
/// Every variant is visible to the caller: there is no representation for
/// "succeeded with nothing extracted", because that is how silent data loss
/// enters a retrieval index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversionOutcome {
    /// The document was converted. Bounded truncation is reported *inside*
    /// the document as [`Completeness::Partial`] plus omissions.
    Converted(ConvertedDocument),
    /// No baseline converter handles this media type.
    Unsupported {
        /// The media type that was resolved, when one could be.
        media_type: Option<MediaType>,
        /// Why the content is not handled.
        detail: String,
    },
    /// The document was recognized but deliberately not converted.
    Skipped {
        /// Why it was skipped.
        reason: SkipReason,
    },
    /// The container or markup is structurally broken.
    Malformed {
        /// What was wrong.
        detail: String,
    },
    /// The configured JSON Lines mapping is invalid and cannot be applied safely.
    InvalidMapping {
        /// What was wrong with the mapping.
        detail: String,
    },
    /// The document is encrypted or password protected.
    Encrypted {
        /// What indicated encryption.
        detail: String,
    },
    /// The document is a recognized format with no text layer - a scanned or
    /// image-only PDF, for example. An OCR pack (task 0189) is what would
    /// convert this.
    NoTextLayer {
        /// What was inspected.
        detail: String,
    },
    /// A hard budget was exceeded before conversion could finish.
    OverBudget {
        /// Which budget stopped the conversion.
        budget: BudgetKind,
        /// The limit that was exceeded.
        limit: u64,
    },
    /// The caller cancelled the conversion.
    Cancelled,
}

impl ConversionOutcome {
    /// The converted document, when the outcome is [`Self::Converted`].
    #[must_use]
    pub fn document(&self) -> Option<&ConvertedDocument> {
        match self {
            Self::Converted(document) => Some(document),
            _ => None,
        }
    }

    /// Stable variant name, for logging and assertions.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Converted(_) => "converted",
            Self::Unsupported { .. } => "unsupported",
            Self::Skipped { .. } => "skipped",
            Self::Malformed { .. } => "malformed",
            Self::InvalidMapping { .. } => "invalid-mapping",
            Self::Encrypted { .. } => "encrypted",
            Self::NoTextLayer { .. } => "no-text-layer",
            Self::OverBudget { .. } => "over-budget",
            Self::Cancelled => "cancelled",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_types_normalize_and_expose_their_charset() {
        let media = MediaType::parse("Text/Plain; charset=UTF-8");
        assert_eq!(media.as_str(), "text/plain");
        assert!(media.is_text());
        assert_eq!(
            MediaType::charset_of("text/plain; charset=\"iso-8859-1\""),
            Some("iso-8859-1".to_owned())
        );
    }

    #[test]
    fn metadata_never_carries_a_path_and_normalizes_its_hints() {
        let metadata = DocumentMetadata::unknown()
            .with_media_type("TEXT/MARKDOWN; charset=utf-8")
            .with_extension(".MD")
            .with_language_hint(" EN-GB ")
            .with_byte_length(12);
        assert_eq!(
            metadata.media_type().map(MediaType::as_str),
            Some("text/markdown")
        );
        assert_eq!(metadata.charset(), Some("utf-8"));
        assert_eq!(metadata.extension(), Some("md"));
        assert_eq!(metadata.language_hint(), Some("en-gb"));
        assert_eq!(metadata.byte_length(), Some(12));
    }

    #[test]
    fn jsonl_mapping_facet_configuration_round_trips_and_defaults_to_empty() {
        let mapping = JsonlFieldMapping {
            body: vec!["text".to_owned()],
            facets: vec![("views".to_owned(), FacetType::Number)],
            ..JsonlFieldMapping::default()
        };
        let stored = serde_json::to_string(&mapping).unwrap();
        assert_eq!(
            serde_json::from_str::<JsonlFieldMapping>(&stored).unwrap(),
            mapping
        );
        assert!(
            serde_json::from_str::<JsonlFieldMapping>(r#"{"body":["text"]}"#)
                .unwrap()
                .facets
                .is_empty()
        );
    }

    #[test]
    fn facet_mappings_reject_collisions_and_searchable_body_conflicts() {
        let collision = JsonlFieldMapping {
            body: vec!["text".to_owned()],
            source: Some("channel.title".to_owned()),
            facets: vec![("source".to_owned(), FacetType::Category)],
            ..JsonlFieldMapping::default()
        };
        assert!(collision.validate().is_err());

        for conflicting in [
            JsonlFieldMapping {
                body: vec!["text".to_owned()],
                facets: vec![("text".to_owned(), FacetType::Text)],
                ..JsonlFieldMapping::default()
            },
            JsonlFieldMapping {
                title: Some("title".to_owned()),
                body: vec!["text".to_owned()],
                facets: vec![("title".to_owned(), FacetType::Text)],
                ..JsonlFieldMapping::default()
            },
            JsonlFieldMapping {
                body: vec!["text".to_owned()],
                extra: vec!["meta".to_owned()],
                facets: vec![("meta".to_owned(), FacetType::Category)],
                ..JsonlFieldMapping::default()
            },
            JsonlFieldMapping {
                body: vec!["text".to_owned()],
                facets: vec![
                    ("views".to_owned(), FacetType::Number),
                    ("views".to_owned(), FacetType::Category),
                ],
                ..JsonlFieldMapping::default()
            },
        ] {
            assert!(conflicting.validate().is_err(), "{conflicting:?}");
        }

        let explicit_override = JsonlFieldMapping {
            body: vec!["text".to_owned()],
            source: Some("source".to_owned()),
            facets: vec![("source".to_owned(), FacetType::Text)],
            ..JsonlFieldMapping::default()
        };
        assert!(explicit_override.validate().is_ok());
    }

    #[test]
    fn facet_mappings_reject_ascii_controls_before_conversion() {
        for key in ["bad\0key", "bad\nkey", "bad\tkey", "bad\u{7f}key"] {
            let mapping = JsonlFieldMapping {
                body: vec!["text".to_owned()],
                facets: vec![(key.to_owned(), FacetType::Text)],
                ..JsonlFieldMapping::default()
            };
            assert!(mapping.validate().is_err(), "{key:?}");
        }
    }

    #[test]
    fn legacy_standard_role_overlaps_and_unconfigured_canonical_facet_keys_remain_valid() {
        let legacy = JsonlFieldMapping {
            title: Some("text".to_owned()),
            body: vec!["text".to_owned()],
            source: Some("text".to_owned()),
            reference: Some("text".to_owned()),
            date: Some("text".to_owned()),
            extra: vec!["text".to_owned()],
            ..JsonlFieldMapping::default()
        };
        assert!(legacy.validate().is_ok());

        let custom_canonical = JsonlFieldMapping {
            body: vec!["text".to_owned()],
            facets: vec![("source".to_owned(), FacetType::Category)],
            ..JsonlFieldMapping::default()
        };
        assert!(custom_canonical.validate().is_ok());

        let actual_collision = JsonlFieldMapping {
            body: vec!["text".to_owned()],
            source: Some("channel".to_owned()),
            facets: vec![("source".to_owned(), FacetType::Category)],
            ..JsonlFieldMapping::default()
        };
        assert!(actual_collision.validate().is_err());
    }

    #[test]
    fn omissions_force_partial_completeness() {
        let complete = ConvertedDocument::new(
            ComponentVersion::new("baseline", 1),
            FormatKind::PlainText,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(complete.completeness(), Completeness::Complete);
        assert!(!complete.is_partial());

        let partial = ConvertedDocument::new(
            ComponentVersion::new("baseline", 1),
            FormatKind::PlainText,
            Vec::new(),
            Vec::new(),
            vec![Omission::UnitLimit { limit: 4 }],
        );
        assert_eq!(partial.completeness(), Completeness::Partial);
        assert!(partial.is_partial());
    }
}
