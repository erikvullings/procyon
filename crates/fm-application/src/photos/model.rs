//! Types of the photo annotation index (task 0425).

use fm_domain::Location;
use fm_metadata::FaceRegion;

/// The lowest star rating that counts as a favourite.
pub(crate) const FAVOURITE_RATING: u8 = 4;

/// Where an indexed value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldSource {
    /// Imported from an XMP sidecar or embedded XMP packet. Authoritative: generated values
    /// never replace it.
    Xmp,
    /// Produced by a stage of this application (a caption model, a tagger, ...).
    Generated,
}

impl FieldSource {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Xmp => "xmp",
            Self::Generated => "generated",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "xmp" => Some(Self::Xmp),
            "generated" => Some(Self::Generated),
            _ => None,
        }
    }
}

/// How a generated value was produced (task 0433). XMP values have no method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GenerationMethod {
    /// A vision model looked at the photo (task 0426).
    Model,
    /// The photo's embedding was compared with a label's (zero-shot tag).
    ZeroShot,
    /// Copied from a near-duplicate photo that has a description.
    Reused,
}

impl GenerationMethod {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::ZeroShot => "zero-shot",
            Self::Reused => "reused",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "model" => Some(Self::Model),
            "zero-shot" => Some(Self::ZeroShot),
            "reused" => Some(Self::Reused),
            _ => None,
        }
    }
}

/// Where a zero-shot tag came from: its method and the similarity score that passed the label's
/// threshold.
#[derive(Debug, Clone, PartialEq)]
pub struct TagOrigin {
    /// The tag text (the label).
    pub tag: String,
    /// How it was produced.
    pub method: GenerationMethod,
    /// Cosine similarity of the photo and the label, when scored.
    pub score: Option<f32>,
}

/// Where a generated description came from. A description without an origin was written by the
/// caption model.
#[derive(Debug, Clone, PartialEq)]
pub struct DescriptionOrigin {
    /// How it was produced.
    pub method: GenerationMethod,
    /// For a reused description: the photo it was copied from.
    pub from: Option<Location>,
}

/// A zero-shot tag to store.
#[derive(Debug, Clone, PartialEq)]
pub struct TagScore {
    /// The label text.
    pub tag: String,
    /// Cosine similarity of the photo and the label.
    pub score: f32,
}

/// A value together with its provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct Sourced<T> {
    /// The value.
    pub value: T,
    /// Where it came from.
    pub source: FieldSource,
}

/// The annotation fields of a photo, for gap filling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhotoField {
    /// The caption.
    Description,
    /// Flat keywords.
    Tag,
    /// Hierarchical keyword paths (`People|Anna`).
    HierarchicalTag,
    /// Names listed as being in the image.
    Person,
    /// Face regions.
    Face,
    /// The star rating (XMP only; a stage never generates one).
    Rating,
}

impl PhotoField {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "description" => Some(Self::Description),
            "tag" => Some(Self::Tag),
            "hierarchical_tag" => Some(Self::HierarchicalTag),
            "person" => Some(Self::Person),
            "face" => Some(Self::Face),
            "rating" => Some(Self::Rating),
            _ => None,
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Description => "description",
            Self::Tag => "tag",
            Self::HierarchicalTag => "hierarchical_tag",
            Self::Person => "person",
            Self::Face => "face",
            Self::Rating => "rating",
        }
    }
}

/// What makes a photo "changed" (task 0425): its own key and its sidecar's.
///
/// A key is opaque: the provider revision when there is one (OneDrive: item id plus `cTag`),
/// otherwise size and modification time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoChangeKey {
    /// The photo's own key.
    pub photo: String,
    /// The sidecar's key; `None` when the photo has no sidecar.
    pub sidecar: Option<String>,
}

/// Everything the index knows about one photo.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoRecord {
    /// The photo's location; also its key in the index and in later vector collections.
    pub location: Location,
    /// The change key the values were produced for.
    pub change_key: PhotoChangeKey,
    /// The caption.
    pub description: Option<Sourced<String>>,
    /// Flat keywords.
    pub tags: Vec<Sourced<String>>,
    /// Hierarchical keyword paths.
    pub hierarchical_tags: Vec<Sourced<String>>,
    /// Names of the people in the image.
    pub persons: Vec<Sourced<String>>,
    /// Face regions.
    pub faces: Vec<Sourced<FaceRegion>>,
    /// The XMP star rating (1 to 5), when the photo carries one.
    pub rating: Option<u8>,
    /// Method and score of the zero-shot tags among `tags` (task 0433); other generated tags
    /// came from the caption model.
    pub tag_origins: Vec<TagOrigin>,
    /// How a generated description was produced; `None` for XMP and for model captions.
    pub description_origin: Option<DescriptionOrigin>,
}

impl PhotoRecord {
    /// Whether the person marked the photo as a favourite: a rating of four stars or more.
    #[must_use]
    pub fn is_favourite(&self) -> bool {
        self.rating.is_some_and(|rating| rating >= FAVOURITE_RATING)
    }

    /// Description, keywords and people as one text for the semantic index (task 0426), or
    /// `None` when the photo has none of them.
    #[must_use]
    pub fn caption_text(&self) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        if let Some(description) = &self.description {
            parts.push(&description.value);
        }
        parts.extend(self.persons.iter().map(|v| v.value.as_str()));
        parts.extend(self.tags.iter().map(|v| v.value.as_str()));
        parts.extend(self.hierarchical_tags.iter().map(|v| v.value.as_str()));
        let text = parts
            .iter()
            .map(|part| part.trim())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        (!text.is_empty()).then_some(text)
    }

    /// Whether any value is stored for `field`.
    #[must_use]
    pub fn has(&self, field: PhotoField) -> bool {
        match field {
            PhotoField::Description => self.description.is_some(),
            PhotoField::Tag => !self.tags.is_empty(),
            PhotoField::HierarchicalTag => !self.hierarchical_tags.is_empty(),
            PhotoField::Person => !self.persons.is_empty(),
            PhotoField::Face => !self.faces.is_empty(),
            PhotoField::Rating => self.rating.is_some(),
        }
    }

    /// Whether a value of `field` came from `source`.
    #[must_use]
    pub fn has_from(&self, field: PhotoField, source: FieldSource) -> bool {
        match field {
            PhotoField::Description => self
                .description
                .as_ref()
                .is_some_and(|v| v.source == source),
            PhotoField::Tag => self.tags.iter().any(|v| v.source == source),
            PhotoField::HierarchicalTag => {
                self.hierarchical_tags.iter().any(|v| v.source == source)
            }
            PhotoField::Person => self.persons.iter().any(|v| v.source == source),
            PhotoField::Face => self.faces.iter().any(|v| v.source == source),
            PhotoField::Rating => source == FieldSource::Xmp && self.rating.is_some(),
        }
    }
}

/// Values a stage generated; applied with [`FieldSource::Generated`] and never over an XMP value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GeneratedFields {
    /// A caption.
    pub description: Option<String>,
    /// Keywords.
    pub tags: Vec<String>,
    /// Names of people recognised.
    pub persons: Vec<String>,
    /// Face regions found.
    pub faces: Vec<FaceRegion>,
}

/// Where a photo was taken: the EXIF GPS position, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhotoPlace {
    /// Degrees north (negative is south).
    pub latitude: f64,
    /// Degrees east (negative is west).
    pub longitude: f64,
}

/// What a photo's own metadata says about when and where it was taken. Both parts are absent when
/// the file has no such tags: nothing is invented.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PhotoCapture {
    /// EXIF `DateTimeOriginal` (else `DateTimeDigitized`), in epoch milliseconds, read as UTC.
    pub taken_at_ms: Option<i64>,
    /// The EXIF GPS position, when both latitude and longitude are present.
    pub place: Option<PhotoPlace>,
}
