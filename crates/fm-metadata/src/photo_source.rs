//! Where a photo came from: camera, screenshot, messaging app, editor (task 0431).
//!
//! A pure, data-driven rule table over metadata that a folder listing, a Graph `photo` facet and
//! a bounded header read already give: file name, parent folder name, size, dimensions, EXIF
//! presence and a software tag. No I/O, no model. Every rule is a row of [`RULES`] with a name,
//! the source it speaks for and a [`Strength`]; the verdict lists the rules that decided it, so a
//! person can see why.
//!
//! # Decision
//!
//! * One source with strong evidence wins. Editor software beats a camera (an edited camera photo
//!   still carries camera EXIF).
//! * Strong evidence for two different sources is a conflict: `unknown`, with all evidence listed.
//!   Offering a camera photo for deletion because it sits in a `WhatsApp Images` folder is worse
//!   than missing it.
//! * Weak evidence alone is `unknown`; two weak rules for the same source decide it (an iOS
//!   WhatsApp image has no telling name, only stripped EXIF and a typical long edge and size).
//! * Content scores (a model's opinion of the picture) are weak rules: they corroborate, never
//!   override strong metadata evidence.
//!
//! Bump [`RULE_TABLE_VERSION`] when a rule changes: stored classifications are redone.

use std::io::Cursor;
use std::sync::LazyLock;

use exif::{In, Reader, Tag, Value};
use regex::Regex;

use crate::xmp_write::upright_image_size;

/// Version of the rule table; stored with every classification.
pub const RULE_TABLE_VERSION: u32 = 1;

/// Similarity of a photo with a content group's labels from which the score counts as evidence.
/// An unmeasured, conservative placeholder like the tag thresholds (task 0433).
pub const CONTENT_SCORE_THRESHOLD: f32 = 0.30;

/// Leading bytes of a photo that [`read_source_signals`] needs (EXIF sits in the first segments).
pub const SOURCE_HEADER_BYTES: usize = 128 * 1024;

/// Where a photo came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhotoSource {
    /// Taken with a camera or phone camera.
    Camera,
    /// A screen capture.
    Screenshot,
    /// Received through a messaging app (WhatsApp, Telegram, Signal, ...).
    Messaging,
    /// Saved from an editor or an export.
    EditedExported,
    /// No telling evidence, or conflicting evidence.
    Unknown,
}

impl PhotoSource {
    /// Every source, in display order.
    pub const ALL: [Self; 5] = [
        Self::Camera,
        Self::Screenshot,
        Self::Messaging,
        Self::EditedExported,
        Self::Unknown,
    ];

    /// The stable stored name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Screenshot => "screenshot",
            Self::Messaging => "messaging",
            Self::EditedExported => "edited-exported",
            Self::Unknown => "unknown",
        }
    }

    /// Parses [`Self::as_str`].
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|source| source.as_str() == value)
    }
}

/// How much a rule proves on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Strength {
    /// Decides alone.
    Strong,
    /// Counts only together with another weak rule for the same source.
    Weak,
}

impl Strength {
    /// The stable stored name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Strong => "strong",
            Self::Weak => "weak",
        }
    }

    /// Parses [`Self::as_str`].
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "strong" => Some(Self::Strong),
            "weak" => Some(Self::Weak),
            _ => None,
        }
    }
}

/// A rule that fired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    /// The rule's name.
    pub rule: &'static str,
    /// The source it speaks for.
    pub source: PhotoSource,
    /// How much it proves.
    pub strength: Strength,
}

/// How a verdict was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Strong evidence for one source.
    StrongEvidence,
    /// At least two weak rules for one source, nothing strong.
    WeakCombined,
    /// No (or too little) evidence.
    NoEvidence,
    /// Strong evidence for several sources, or weak evidence for several with no strong.
    Conflict,
}

/// The verdict and the evidence that decided it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceClassification {
    /// The source.
    pub source: PhotoSource,
    /// The rules behind it (all that fired for a conflict or no decision).
    pub evidence: Vec<Evidence>,
    /// How the verdict was reached.
    pub decision: Decision,
}

/// What EXIF told, from [`read_source_signals`] and the Graph facet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExifSignals {
    /// The file has an EXIF block with at least one tag.
    pub present: bool,
    /// Camera make or model is recorded.
    pub camera: bool,
    /// Exposure time, aperture, ISO or focal length is recorded.
    pub exposure: bool,
    /// A GPS position is recorded.
    pub gps: bool,
    /// The software tag.
    pub software: Option<String>,
}

/// What a bounded header read gave.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HeaderSignals {
    /// EXIF facts.
    pub exif: ExifSignals,
    /// Displayed width and height, when the header tells.
    pub dimensions: Option<(u32, u32)>,
}

/// Similarity scores of the content groups (optional; needs the Gemma `photos` vectors).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ContentSignals {
    /// Best similarity with the messaging/meme labels.
    pub messaging: Option<f32>,
    /// Best similarity with the screenshot labels.
    pub screenshot: Option<f32>,
}

/// Everything the rules look at.
#[derive(Debug, Clone, Copy, Default)]
pub struct SourceInputs<'a> {
    /// The file name.
    pub file_name: &'a str,
    /// The name of the folder containing the file.
    pub folder_name: Option<&'a str>,
    /// File size in bytes.
    pub size_bytes: Option<u64>,
    /// Displayed width and height.
    pub dimensions: Option<(u32, u32)>,
    /// EXIF facts (merge the Graph facet in: camera, GPS).
    pub exif: Option<&'a ExifSignals>,
    /// Content scores.
    pub content: ContentSignals,
}

#[derive(Debug, Clone, Copy)]
enum Target {
    FileName,
    FolderName,
}

struct NameRule {
    name: &'static str,
    target: Target,
    source: PhotoSource,
    strength: Strength,
    pattern: &'static str,
}

const fn name_rule(
    name: &'static str,
    target: Target,
    source: PhotoSource,
    strength: Strength,
    pattern: &'static str,
) -> NameRule {
    NameRule {
        name,
        target,
        source,
        strength,
        pattern,
    }
}

use PhotoSource::{Camera, EditedExported, Messaging, Screenshot};
use Strength::{Strong, Weak};
use Target::{FileName, FolderName};

/// The name and folder rows of the table (case-insensitive patterns). The metadata rows
/// (EXIF, dimensions, size, software, content) are in [`metadata_evidence`].
const RULES: &[NameRule] = &[
    // Messaging: file names.
    name_rule(
        "name-whatsapp-android",
        FileName,
        Messaging,
        Strong,
        r"^(?:IMG|VID|AUD|PTT|DOC|STK)-\d{8}-WA\d{3,}",
    ),
    name_rule(
        "name-whatsapp-export",
        FileName,
        Messaging,
        Strong,
        r"^WhatsApp[ _](?:Image|Video|Bild|Immagine|Imagen|Imagem|Afbeelding|Foto)",
    ),
    name_rule(
        "name-telegram",
        FileName,
        Messaging,
        Strong,
        r"^(?:photo_\d+@\d{2}-\d{2}-\d{4}_\d{2}-\d{2}-\d{2}|photo_\d{4}-\d{2}-\d{2}_\d{2}-\d{2}-\d{2}|telegram-cloud-photo)",
    ),
    name_rule(
        "name-signal",
        FileName,
        Messaging,
        Strong,
        r"^signal-(?:attachment-)?\d{4}-\d{2}-\d{2}-\d{2}-\d{2}-\d{2}",
    ),
    name_rule(
        "name-messenger",
        FileName,
        Messaging,
        Strong,
        r"^(?:received_\d{6,}|FB_IMG_\d{10,})",
    ),
    // Messaging: folders.
    name_rule(
        "folder-whatsapp",
        FolderName,
        Messaging,
        Strong,
        r"whatsapp",
    ),
    name_rule(
        "folder-messaging-app",
        FolderName,
        Messaging,
        Strong,
        r"^(?:telegram|signal|viber|messenger|line)(?:[ _-].*)?$",
    ),
    // Screenshots: file names.
    name_rule(
        "name-screenshot",
        FileName,
        Screenshot,
        Strong,
        r"^Screenshot(?:[ _-]|\d|\()",
    ),
    name_rule(
        "name-screenshot-macos-legacy",
        FileName,
        Screenshot,
        Strong,
        r"^Screen ?Shot \d{4}-\d{2}-\d{2} at ",
    ),
    name_rule(
        "name-screenshot-localised",
        FileName,
        Screenshot,
        Strong,
        r"^(?:Bildschirmfoto|Schermafbeelding|Capture d.écran|Captura de pantalla|Captura de ecrã|Istantanea schermo|Zrzut ekranu)[ _]\d{4}-\d{2}-\d{2}",
    ),
    name_rule(
        "name-screen-capture",
        FileName,
        Screenshot,
        Strong,
        r"^(?:Screen[ _-]?Capture|Snip(?:ping)?[ _-]?Tool|Snip[ _-]\d)",
    ),
    // iOS names a screenshot like a photo; only a PNG named like that hints at it.
    name_rule(
        "name-ios-png",
        FileName,
        Screenshot,
        Weak,
        r"^IMG_\d{4,5}\.png$",
    ),
    name_rule(
        "folder-screenshots",
        FolderName,
        Screenshot,
        Strong,
        r"^(?:screen ?shots?|schermafbeeldingen|bildschirmfotos?|captures? d.écran|capturas de pantalla|screen captures?)$",
    ),
    // Cameras: names a camera or phone camera gives (weak: anyone can rename a file).
    name_rule(
        "name-camera",
        FileName,
        Camera,
        Weak,
        r"^(?:IMG|DSC|DSCN|DSCF|PXL|MVIMG|P)_?\d{4,}|^(?:IMG|PXL)_\d{8}_\d{6}|^_DSC\d+",
    ),
    // Edited or exported (weak: a name can say anything).
    name_rule(
        "name-edited-suffix",
        FileName,
        EditedExported,
        Weak,
        r"[-_ ](?:edited|exported|bearbeitet|collage|effects|animation|retouched)(?:[-_ .(]|$)",
    ),
];

/// Editor software tags (substring, case-insensitive).
const EDITOR_SOFTWARE: &[&str] = &[
    "photoshop",
    "lightroom",
    "adobe",
    "gimp",
    "snapseed",
    "pixelmator",
    "affinity",
    "canva",
    "picasa",
    "paint.net",
    "darktable",
    "capture one",
    "photoscape",
    "luminar",
    "vsco",
    "facetune",
    "photoshop express",
    "microsoft windows photo",
    "rawtherapee",
];

/// Long edges that messaging apps recompress to.
const MESSAGING_LONG_EDGES: [u32; 2] = [1600, 2560];

/// Largest file size of a typical recompressed messaging image.
const MESSAGING_MAX_BYTES: u64 = 700_000;

/// Most bytes per pixel of a typical recompressed messaging image.
const MESSAGING_MAX_BYTES_PER_PIXEL: f64 = 0.2;

/// Common phone screen resolutions (portrait; a landscape screenshot is the same pair swapped).
const SCREEN_SIZES: &[(u32, u32)] = &[
    (640, 960),
    (640, 1136),
    (720, 1280),
    (720, 1560),
    (720, 1600),
    (750, 1334),
    (750, 1624),
    (828, 1792),
    (1080, 1920),
    (1080, 2160),
    (1080, 2220),
    (1080, 2280),
    (1080, 2340),
    (1080, 2400),
    (1080, 2408),
    (1125, 2436),
    (1170, 2532),
    (1179, 2556),
    (1206, 2622),
    (1242, 2208),
    (1242, 2688),
    (1284, 2778),
    (1290, 2796),
    (1320, 2868),
    (1440, 2560),
    (1440, 2960),
    (1440, 3040),
    (1440, 3120),
    (1440, 3200),
];

static COMPILED: LazyLock<Vec<(&'static NameRule, Regex)>> = LazyLock::new(|| {
    RULES
        .iter()
        .filter_map(|rule| {
            Regex::new(&format!("(?i){}", rule.pattern))
                .ok()
                .map(|pattern| (rule, pattern))
        })
        .collect()
});

/// Names of every rule in the table (name/folder rows and the fixed metadata rows).
#[must_use]
pub fn rule_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = RULES.iter().map(|rule| rule.name).collect();
    names.extend(METADATA_RULE_NAMES);
    names
}

const METADATA_RULE_NAMES: [&str; 9] = [
    "exif-camera-capture",
    "exif-camera-make-model",
    "exif-gps",
    "software-editor",
    "exif-stripped-messaging-edge",
    "messaging-small-file",
    "device-screen-size",
    "content-messaging",
    "content-screenshot",
];

fn extension(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_ascii_lowercase())
}

fn metadata_evidence(inputs: &SourceInputs<'_>, out: &mut Vec<Evidence>) {
    let mut push = |rule: &'static str, source: PhotoSource, strength: Strength| {
        out.push(Evidence {
            rule,
            source,
            strength,
        });
    };
    let default_exif = ExifSignals::default();
    let exif = inputs.exif.unwrap_or(&default_exif);
    if exif.camera && (exif.exposure || exif.gps) {
        push("exif-camera-capture", Camera, Strong);
    } else if exif.camera {
        push("exif-camera-make-model", Camera, Weak);
    }
    if exif.gps {
        push("exif-gps", Camera, Weak);
    }
    if let Some(software) = &exif.software {
        let lowercase = software.to_ascii_lowercase();
        if EDITOR_SOFTWARE
            .iter()
            .any(|editor| lowercase.contains(editor))
        {
            push("software-editor", EditedExported, Strong);
        }
    }
    let extension = extension(inputs.file_name);
    let stripped = !exif.camera && !exif.exposure && !exif.gps;
    let long_edge = inputs.dimensions.map(|(width, height)| width.max(height));
    let is_jpeg = matches!(extension.as_deref(), Some("jpg" | "jpeg"));
    if is_jpeg && stripped && long_edge.is_some_and(|edge| MESSAGING_LONG_EDGES.contains(&edge)) {
        push("exif-stripped-messaging-edge", Messaging, Weak);
    }
    if is_jpeg
        && stripped
        && let (Some(size), Some((width, height))) = (inputs.size_bytes, inputs.dimensions)
    {
        let pixels = f64::from(width) * f64::from(height);
        #[allow(clippy::cast_precision_loss)]
        let per_pixel = size as f64 / pixels.max(1.0);
        if size <= MESSAGING_MAX_BYTES && per_pixel <= MESSAGING_MAX_BYTES_PER_PIXEL {
            push("messaging-small-file", Messaging, Weak);
        }
    }
    if !exif.camera
        && let Some((width, height)) = inputs.dimensions
        && SCREEN_SIZES
            .iter()
            .any(|&(w, h)| (width == w && height == h) || (width == h && height == w))
    {
        push("device-screen-size", Screenshot, Weak);
    }
    if inputs
        .content
        .messaging
        .is_some_and(|score| score >= CONTENT_SCORE_THRESHOLD)
    {
        push("content-messaging", Messaging, Weak);
    }
    if inputs
        .content
        .screenshot
        .is_some_and(|score| score >= CONTENT_SCORE_THRESHOLD)
    {
        push("content-screenshot", Screenshot, Weak);
    }
}

/// Classifies a photo and returns the evidence that decided it.
#[must_use]
pub fn classify_source(inputs: &SourceInputs<'_>) -> SourceClassification {
    let mut fired: Vec<Evidence> = Vec::new();
    for (rule, pattern) in COMPILED.iter() {
        let subject = match rule.target {
            FileName => Some(inputs.file_name),
            FolderName => inputs.folder_name,
        };
        if subject.is_some_and(|subject| pattern.is_match(subject)) {
            fired.push(Evidence {
                rule: rule.name,
                source: rule.source,
                strength: rule.strength,
            });
        }
    }
    metadata_evidence(inputs, &mut fired);

    let mut strong: Vec<PhotoSource> = Vec::new();
    for evidence in fired.iter().filter(|e| e.strength == Strength::Strong) {
        if !strong.contains(&evidence.source) {
            strong.push(evidence.source);
        }
    }
    // An edited camera photo still has camera EXIF: the editor wins over the camera.
    if strong.contains(&EditedExported) {
        strong.retain(|source| *source != Camera);
    }
    let of_source = |source: PhotoSource| -> Vec<Evidence> {
        fired
            .iter()
            .filter(|evidence| evidence.source == source)
            .cloned()
            .collect()
    };
    match strong.as_slice() {
        [source] => {
            return SourceClassification {
                source: *source,
                evidence: of_source(*source),
                decision: Decision::StrongEvidence,
            };
        }
        [] => {}
        _ => {
            return SourceClassification {
                source: PhotoSource::Unknown,
                evidence: fired,
                decision: Decision::Conflict,
            };
        }
    }
    let combined: Vec<PhotoSource> = PhotoSource::ALL
        .into_iter()
        .filter(|source| {
            fired
                .iter()
                .filter(|e| e.source == *source && e.strength == Strength::Weak)
                .count()
                >= 2
        })
        .collect();
    match combined.as_slice() {
        [source] => SourceClassification {
            source: *source,
            evidence: of_source(*source),
            decision: Decision::WeakCombined,
        },
        [] => SourceClassification {
            source: PhotoSource::Unknown,
            evidence: fired,
            decision: Decision::NoEvidence,
        },
        _ => SourceClassification {
            source: PhotoSource::Unknown,
            evidence: fired,
            decision: Decision::Conflict,
        },
    }
}

fn exif_text(field: &exif::Field) -> Option<String> {
    match &field.value {
        Value::Ascii(values) => values
            .first()
            .map(|bytes| {
                String::from_utf8_lossy(bytes)
                    .trim_matches(['\0', ' '])
                    .to_owned()
            })
            .filter(|text| !text.is_empty()),
        _ => None,
    }
}

/// Reads the facts the rules need from the leading bytes of an image: EXIF camera, exposure, GPS
/// and software, and the displayed size. Malformed input gives empty signals, never an error.
#[must_use]
pub fn read_source_signals(header: &[u8]) -> HeaderSignals {
    let mut signals = HeaderSignals {
        dimensions: upright_image_size(header),
        ..HeaderSignals::default()
    };
    let Ok(exif) = Reader::new().read_from_container(&mut Cursor::new(header)) else {
        return signals;
    };
    let field = |tag| exif.get_field(tag, In::PRIMARY);
    signals.exif.present = exif.fields().next().is_some();
    signals.exif.camera = field(Tag::Make).and_then(exif_text).is_some()
        || field(Tag::Model).and_then(exif_text).is_some();
    signals.exif.exposure = [
        Tag::ExposureTime,
        Tag::FNumber,
        Tag::PhotographicSensitivity,
        Tag::FocalLength,
    ]
    .into_iter()
    .any(|tag| field(tag).is_some());
    signals.exif.gps = field(Tag::GPSLatitude).is_some() && field(Tag::GPSLongitude).is_some();
    signals.exif.software = field(Tag::Software).and_then(exif_text);
    signals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exif(camera: bool, exposure: bool, gps: bool) -> ExifSignals {
        ExifSignals {
            present: camera || exposure || gps,
            camera,
            exposure,
            gps,
            software: None,
        }
    }

    fn classify(
        file_name: &str,
        folder: &str,
        size: u64,
        dimensions: (u32, u32),
        exif: &ExifSignals,
    ) -> SourceClassification {
        classify_source(&SourceInputs {
            file_name,
            folder_name: Some(folder),
            size_bytes: Some(size),
            dimensions: Some(dimensions),
            exif: Some(exif),
            content: ContentSignals::default(),
        })
    }

    fn rules(verdict: &SourceClassification) -> Vec<&'static str> {
        verdict.evidence.iter().map(|e| e.rule).collect()
    }

    #[test]
    fn every_pattern_of_the_table_compiles() {
        assert_eq!(COMPILED.len(), RULES.len());
        let names = rule_names();
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), names.len(), "rule names are unique");
    }

    #[test]
    fn android_whatsapp_names_are_messaging() {
        let none = ExifSignals::default();
        for name in [
            "IMG-20230504-WA0012.jpg",
            "IMG-20231231-WA0001.jpeg",
            "VID-20230504-WA0003.mp4",
            "img-20230504-wa0012.JPG",
        ] {
            let verdict = classify(name, "Pictures", 150_000, (1280, 960), &none);
            assert_eq!(verdict.source, PhotoSource::Messaging, "{name}");
            assert_eq!(verdict.decision, Decision::StrongEvidence);
            assert!(rules(&verdict).contains(&"name-whatsapp-android"));
        }
    }

    #[test]
    fn whatsapp_desktop_export_and_folders_are_messaging() {
        let none = ExifSignals::default();
        let by_name = classify(
            "WhatsApp Image 2023-05-04 at 10.11.12.jpeg",
            "Downloads",
            90_000,
            (1024, 768),
            &none,
        );
        assert_eq!(by_name.source, PhotoSource::Messaging);
        for folder in ["WhatsApp Images", "WhatsApp Animated Gifs", "whatsapp"] {
            let verdict = classify("a1b2.jpg", folder, 90_000, (1024, 768), &none);
            assert_eq!(verdict.source, PhotoSource::Messaging, "{folder}");
            assert!(rules(&verdict).contains(&"folder-whatsapp"));
        }
    }

    #[test]
    fn telegram_and_signal_patterns_are_messaging() {
        let none = ExifSignals::default();
        for (name, folder, rule) in [
            (
                "photo_12@28-02-2021_10-11-12.jpg",
                "Telegram Images",
                "name-telegram",
            ),
            (
                "photo_2021-02-28_10-11-12.jpg",
                "ChatExport_2021",
                "name-telegram",
            ),
            (
                "signal-2023-05-04-10-11-12-123.jpg",
                "Pictures",
                "name-signal",
            ),
            (
                "signal-attachment-2023-05-04-10-11-12-123.jpeg",
                "Pictures",
                "name-signal",
            ),
            ("received_1234567890123.jpeg", "Pictures", "name-messenger"),
            ("FB_IMG_1612345678901.jpg", "Pictures", "name-messenger"),
        ] {
            let verdict = classify(name, folder, 120_000, (1280, 960), &none);
            assert_eq!(verdict.source, PhotoSource::Messaging, "{name}");
            assert!(
                rules(&verdict).contains(&rule),
                "{name}: {:?}",
                rules(&verdict)
            );
        }
        let folder = classify("x.jpg", "Telegram", 120_000, (1280, 960), &none);
        assert_eq!(folder.source, PhotoSource::Messaging);
        let signal = classify("x.jpg", "Signal", 120_000, (1280, 960), &none);
        assert_eq!(signal.source, PhotoSource::Messaging);
        // "Signals" is not the app.
        let other = classify(
            "x.jpg",
            "Signals and Systems",
            4_000_000,
            (4000, 3000),
            &none,
        );
        assert_eq!(other.source, PhotoSource::Unknown);
    }

    #[test]
    fn screenshots_on_every_platform_are_recognised() {
        let none = ExifSignals::default();
        for (name, rule) in [
            ("Screenshot_20230504-101112.png", "name-screenshot"),
            ("Screenshot_20230504-101112_Chrome.jpg", "name-screenshot"),
            (
                "Screenshot_2023-05-04-10-11-12-123_com.app.png",
                "name-screenshot",
            ),
            ("Screenshot (12).png", "name-screenshot"),
            ("Screenshot 2023-05-04 101112.png", "name-screenshot"),
            ("Screenshot 2023-05-04 at 10.11.12.png", "name-screenshot"),
            (
                "Screen Shot 2023-05-04 at 10.11.12 AM.png",
                "name-screenshot-macos-legacy",
            ),
            (
                "Schermafbeelding 2023-05-04 om 10.11.12.png",
                "name-screenshot-localised",
            ),
            (
                "Bildschirmfoto 2023-05-04 um 10.11.12.png",
                "name-screenshot-localised",
            ),
            (
                "Capture d’écran 2023-05-04 à 10.11.12.png",
                "name-screenshot-localised",
            ),
        ] {
            let verdict = classify(name, "Pictures", 300_000, (1920, 1080), &none);
            assert_eq!(verdict.source, PhotoSource::Screenshot, "{name}");
            assert!(
                rules(&verdict).contains(&rule),
                "{name}: {:?}",
                rules(&verdict)
            );
        }
        let folder = classify("a.png", "Screenshots", 300_000, (1920, 1080), &none);
        assert_eq!(folder.source, PhotoSource::Screenshot);
    }

    #[test]
    fn an_ios_screenshot_needs_its_png_name_and_a_screen_size_together() {
        let none = ExifSignals::default();
        let name_only = classify("IMG_1234.PNG", "Camera Roll", 900_000, (3000, 2000), &none);
        assert_eq!(name_only.source, PhotoSource::Unknown);
        let size_and_name = classify("IMG_1234.PNG", "Camera Roll", 900_000, (1170, 2532), &none);
        assert_eq!(size_and_name.source, PhotoSource::Screenshot);
        assert_eq!(size_and_name.decision, Decision::WeakCombined);
        assert_eq!(
            rules(&size_and_name),
            vec!["name-ios-png", "device-screen-size"]
        );
        // Landscape screenshot.
        let landscape = classify("IMG_1235.PNG", "Camera Roll", 900_000, (2532, 1170), &none);
        assert_eq!(landscape.source, PhotoSource::Screenshot);
    }

    #[test]
    fn a_png_alone_is_unknown() {
        let none = ExifSignals::default();
        let verdict = classify("diagram.png", "Work", 80_000, (800, 600), &none);
        assert_eq!(verdict.source, PhotoSource::Unknown);
        assert_eq!(verdict.decision, Decision::NoEvidence);
    }

    #[test]
    fn ios_whatsapp_is_stripped_exif_plus_a_typical_edge_and_size() {
        let stripped = exif(false, false, false);
        let ios = classify(
            "IMG_4821.JPG",
            "Camera Roll",
            210_000,
            (1600, 1200),
            &stripped,
        );
        assert_eq!(ios.source, PhotoSource::Messaging);
        assert_eq!(ios.decision, Decision::WeakCombined);
        assert!(rules(&ios).contains(&"exif-stripped-messaging-edge"));
        assert!(rules(&ios).contains(&"messaging-small-file"));

        let large = classify(
            "IMG_4822.JPG",
            "Camera Roll",
            280_000,
            (2560, 1920),
            &stripped,
        );
        assert_eq!(large.source, PhotoSource::Messaging);
    }

    #[test]
    fn a_weak_signal_alone_is_not_enough() {
        let stripped = exif(false, false, false);
        // The edge matches, the file is large: only one weak rule.
        let big = classify(
            "IMG_9000.JPG",
            "Camera Roll",
            3_000_000,
            (1600, 1200),
            &stripped,
        );
        assert_eq!(big.source, PhotoSource::Unknown);
        assert_eq!(big.decision, Decision::NoEvidence);
        // Small file, other edge: one weak rule.
        let small = classify("pic.jpg", "Misc", 90_000, (1000, 750), &stripped);
        assert_eq!(small.source, PhotoSource::Unknown);
    }

    #[test]
    fn camera_exif_makes_a_camera_photo_and_blocks_the_weak_messaging_rules() {
        let camera = exif(true, true, true);
        let verdict = classify(
            "IMG_4823.JPG",
            "Camera Roll",
            450_000,
            (1600, 1200),
            &camera,
        );
        assert_eq!(verdict.source, PhotoSource::Camera);
        assert_eq!(verdict.decision, Decision::StrongEvidence);
        assert!(rules(&verdict).contains(&"exif-camera-capture"));
        assert!(!rules(&verdict).contains(&"exif-stripped-messaging-edge"));
    }

    #[test]
    fn camera_make_model_with_a_camera_name_combine_to_a_camera() {
        let make_only = exif(true, false, false);
        let verdict = classify(
            "PXL_20230504_101112345.jpg",
            "Camera",
            2_000_000,
            (4080, 3072),
            &make_only,
        );
        assert_eq!(verdict.source, PhotoSource::Camera);
        assert_eq!(verdict.decision, Decision::WeakCombined);
        let alone = classify("holiday.jpg", "Trips", 2_000_000, (4080, 3072), &make_only);
        assert_eq!(alone.source, PhotoSource::Unknown);
    }

    #[test]
    fn an_editor_software_tag_beats_camera_exif() {
        let mut edited = exif(true, true, false);
        edited.software = Some("Adobe Photoshop Lightroom Classic 12.3 (Windows)".to_owned());
        let verdict = classify(
            "IMG_0001-Edit.jpg",
            "Export",
            3_000_000,
            (4000, 3000),
            &edited,
        );
        assert_eq!(verdict.source, PhotoSource::EditedExported);
        assert_eq!(verdict.decision, Decision::StrongEvidence);
        assert!(rules(&verdict).contains(&"software-editor"));
        let mut phone = exif(true, true, false);
        phone.software = Some("17.1.2".to_owned());
        let plain = classify(
            "IMG_0002.jpg",
            "Camera Roll",
            3_000_000,
            (4000, 3000),
            &phone,
        );
        assert_eq!(plain.source, PhotoSource::Camera);
    }

    #[test]
    fn strong_evidence_for_two_sources_is_a_conflict_not_a_guess() {
        let camera = exif(true, true, true);
        let verdict = classify(
            "IMG_5000.JPG",
            "WhatsApp Images",
            450_000,
            (4000, 3000),
            &camera,
        );
        assert_eq!(verdict.source, PhotoSource::Unknown);
        assert_eq!(verdict.decision, Decision::Conflict);
        assert!(rules(&verdict).contains(&"folder-whatsapp"));
        assert!(rules(&verdict).contains(&"exif-camera-capture"));
    }

    #[test]
    fn content_scores_corroborate_but_never_override_strong_metadata() {
        let camera = exif(true, true, true);
        let inputs = SourceInputs {
            file_name: "IMG_6000.JPG",
            folder_name: Some("Camera Roll"),
            size_bytes: Some(2_000_000),
            dimensions: Some((4000, 3000)),
            exif: Some(&camera),
            content: ContentSignals {
                messaging: Some(0.9),
                screenshot: Some(0.9),
            },
        };
        let verdict = classify_source(&inputs);
        assert_eq!(verdict.source, PhotoSource::Camera);
        // A content score alone decides nothing.
        let none = ExifSignals::default();
        let alone = classify_source(&SourceInputs {
            exif: Some(&none),
            dimensions: Some((1000, 700)),
            size_bytes: Some(4_000_000),
            ..inputs
        });
        assert_eq!(alone.source, PhotoSource::Unknown);
        // With one metadata signal it tips the decision, and says so.
        let stripped = exif(false, false, false);
        let tipped = classify_source(&SourceInputs {
            exif: Some(&stripped),
            dimensions: Some((1600, 1200)),
            size_bytes: Some(4_000_000),
            content: ContentSignals {
                messaging: Some(0.4),
                screenshot: None,
            },
            ..inputs
        });
        assert_eq!(tipped.source, PhotoSource::Messaging);
        assert!(rules(&tipped).contains(&"content-messaging"));
    }

    #[test]
    fn a_mixed_folder_is_classified_per_photo_whatever_the_listing_order() {
        let stripped = exif(false, false, false);
        let camera = exif(true, true, true);
        let listing = [
            (
                "IMG-20230504-WA0001.jpg",
                120_000,
                (1280, 960),
                &stripped,
                PhotoSource::Messaging,
            ),
            (
                "IMG_7001.JPG",
                2_500_000,
                (4032, 3024),
                &camera,
                PhotoSource::Camera,
            ),
            (
                "Screenshot_20230504-101112.png",
                400_000,
                (1080, 2400),
                &stripped,
                PhotoSource::Screenshot,
            ),
            (
                "IMG_7002.JPG",
                190_000,
                (1600, 1200),
                &stripped,
                PhotoSource::Messaging,
            ),
            (
                "IMG_7003.JPG",
                2_600_000,
                (4032, 3024),
                &camera,
                PhotoSource::Camera,
            ),
            (
                "scan.jpg",
                3_000_000,
                (2480, 3508),
                &stripped,
                PhotoSource::Unknown,
            ),
        ];
        let expected = |reversed: bool| -> Vec<PhotoSource> {
            let mut order: Vec<_> = listing.iter().collect();
            if reversed {
                order.reverse();
            }
            order
                .iter()
                .map(|(name, size, dims, exif, _)| {
                    classify(name, "Camera Roll", *size, *dims, exif).source
                })
                .collect()
        };
        let forward = expected(false);
        let mut backward = expected(true);
        backward.reverse();
        assert_eq!(forward, backward);
        assert_eq!(forward, listing.iter().map(|row| row.4).collect::<Vec<_>>());
    }

    #[test]
    fn header_signals_tell_camera_exif_from_stripped_exif() {
        // Minimal JPEG with an EXIF APP1 holding Make, Model and ExposureTime.
        let with_camera = jpeg_with_exif(&[
            (0x010F, 2, b"Canon\0".to_vec()),
            (0x0110, 2, b"EOS R\0".to_vec()),
        ]);
        let signals = read_source_signals(&with_camera);
        assert!(signals.exif.present);
        assert!(signals.exif.camera);
        assert!(!signals.exif.gps);
        let software = jpeg_with_exif(&[(0x0131, 2, b"GIMP 2.10\0".to_vec())]);
        let signals = read_source_signals(&software);
        assert!(!signals.exif.camera);
        assert_eq!(signals.exif.software.as_deref(), Some("GIMP 2.10"));
        let plain = read_source_signals(&jpeg_with_exif(&[]));
        assert!(!plain.exif.present);
        assert!(!plain.exif.camera);
        assert_eq!(plain.dimensions, Some((8, 6)));
        assert_eq!(
            read_source_signals(b"not an image"),
            HeaderSignals::default()
        );
    }

    /// An 8x6 JPEG with ASCII EXIF entries `(tag, type, data)` in IFD0 (none: no APP1).
    fn jpeg_with_exif(entries: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut image = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(8, 6))
            .write_to(&mut Cursor::new(&mut image), image::ImageFormat::Jpeg)
            .expect("jpeg");
        if entries.is_empty() {
            return image;
        }
        let mut tiff = b"MM\0*\0\0\0\x08".to_vec();
        tiff.extend((entries.len() as u16).to_be_bytes());
        let data_start = 8 + 2 + entries.len() * 12 + 4;
        let mut data = Vec::new();
        for (tag, kind, bytes) in entries {
            tiff.extend(tag.to_be_bytes());
            tiff.extend(kind.to_be_bytes());
            tiff.extend((bytes.len() as u32).to_be_bytes());
            tiff.extend(((data_start + data.len()) as u32).to_be_bytes());
            data.extend(bytes);
            if data.len() % 2 == 1 {
                data.push(0);
            }
        }
        tiff.extend(0_u32.to_be_bytes());
        tiff.extend(data);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend(((app1.len() + 2) as u16).to_be_bytes());
        out.extend(app1);
        out.extend(&image[2..]);
        out
    }
}
