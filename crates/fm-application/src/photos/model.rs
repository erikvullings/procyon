//! Types of the photo annotation index (task 0425).

use fm_domain::Location;
use fm_metadata::FaceRegion;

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
}

impl PhotoField {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Description => "description",
            Self::Tag => "tag",
            Self::HierarchicalTag => "hierarchical_tag",
            Self::Person => "person",
            Self::Face => "face",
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
}

impl PhotoRecord {
    /// Whether any value is stored for `field`.
    #[must_use]
    pub fn has(&self, field: PhotoField) -> bool {
        match field {
            PhotoField::Description => self.description.is_some(),
            PhotoField::Tag => !self.tags.is_empty(),
            PhotoField::HierarchicalTag => !self.hierarchical_tags.is_empty(),
            PhotoField::Person => !self.persons.is_empty(),
            PhotoField::Face => !self.faces.is_empty(),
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
