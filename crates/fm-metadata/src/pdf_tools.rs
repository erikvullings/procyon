//! Structural PDF edits (task 0537): merge, split, extract, delete and rotate pages, pictures to
//! PDF, and compression by shrinking embedded pictures. Pages are never rasterised.
//!
//! A protected input stays protected: its encryption is applied to the result unless the caller
//! asks for it to be removed.

use std::io::Cursor;

use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::{DynamicImage, ImageDecoder, ImageFormat, imageops::FilterType};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, EncryptionState, Object, ObjectId, Stream, dictionary};

/// Page attributes a page may inherit from the page tree.
const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
const MAX_PICTURE_PIXELS: u64 = 120_000_000;

/// Why a PDF could not be edited.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PdfError {
    /// Not a readable PDF.
    #[error("not a readable PDF: {0}")]
    Unreadable(String),
    /// Encrypted, and the password is missing or wrong.
    #[error("the PDF is protected by a password")]
    PasswordRequired,
    /// The page selection is not valid for this document.
    #[error("invalid page selection: {0}")]
    InvalidPages(String),
    /// A picture could not be placed on a page.
    #[error("not a readable picture: {0}")]
    Picture(String),
    /// Compression did not make the file smaller.
    #[error("the PDF cannot be made smaller")]
    NoGain,
    /// The result could not be written.
    #[error("the PDF could not be written: {0}")]
    Write(String),
}

/// A loaded PDF and the protection it came with.
pub struct PdfSource {
    document: Document,
    protection: Option<EncryptionState>,
}

impl std::fmt::Debug for PdfSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PdfSource")
            .field("pages", &self.page_count())
            .field("protected", &self.protection.is_some())
            .finish()
    }
}

/// Reads a PDF. Files that are encrypted with an empty password open without one.
pub fn load_pdf(bytes: &[u8], password: Option<&str>) -> Result<PdfSource, PdfError> {
    let unreadable = |error: lopdf::Error| PdfError::Unreadable(error.to_string());
    let probe = Document::load_mem(bytes);
    let locked = match &probe {
        Ok(document) => document.is_encrypted(),
        Err(lopdf::Error::Decryption(_) | lopdf::Error::InvalidPassword) => true,
        Err(_) => false,
    };
    let document = if locked {
        let options = lopdf::LoadOptions::with_password(password.unwrap_or_default());
        Document::load_mem_with_options(bytes, options).map_err(|_| PdfError::PasswordRequired)?
    } else {
        probe.map_err(unreadable)?
    };
    if document.is_encrypted() {
        return Err(PdfError::PasswordRequired);
    }
    let protection = document.encryption_state.clone();
    Ok(PdfSource {
        document,
        protection,
    })
}

impl PdfSource {
    /// Number of pages.
    #[must_use]
    pub fn page_count(&self) -> u32 {
        u32::try_from(self.document.get_pages().len()).unwrap_or(u32::MAX)
    }
}

/// Parses `1-3, 5, 8-` into one page list per comma-separated part; pages count from 1.
pub fn parse_page_ranges(spec: &str, page_count: u32) -> Result<Vec<Vec<u32>>, PdfError> {
    let invalid = |part: &str| PdfError::InvalidPages(part.to_owned());
    let mut groups = Vec::new();
    for part in spec
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        let number = |text: &str| text.trim().parse::<u32>().map_err(|_| invalid(part));
        let (first, last) = match part.split_once('-') {
            None => (number(part)?, number(part)?),
            Some((first, last)) => (
                number(first)?,
                if last.trim().is_empty() {
                    page_count
                } else {
                    number(last)?
                },
            ),
        };
        if first == 0 || first > last || last > page_count {
            return Err(invalid(part));
        }
        groups.push((first..=last).collect());
    }
    if groups.is_empty() {
        return Err(invalid(spec));
    }
    Ok(groups)
}

/// Groups of `size` consecutive pages; the last may be shorter.
#[must_use]
pub fn every_n_pages(page_count: u32, size: u32) -> Vec<Vec<u32>> {
    let pages: Vec<u32> = (1..=page_count).collect();
    pages
        .chunks(size.max(1) as usize)
        .map(<[u32]>::to_vec)
        .collect()
}

fn save(mut document: Document, protection: Option<&EncryptionState>) -> Result<Vec<u8>, PdfError> {
    let write = |error: &dyn std::fmt::Display| PdfError::Write(error.to_string());
    document.encryption_state = None;
    if let Some(protection) = protection {
        document
            .encrypt(protection)
            .map_err(|error| write(&error))?;
    }
    let mut bytes = Vec::new();
    document
        .save_to(&mut bytes)
        .map_err(|error| write(&error))?;
    Ok(bytes)
}

/// The document with only `pages` (1-based, any order; they keep their document order).
pub fn extract_pages(
    source: &PdfSource,
    pages: &[u32],
    keep_protection: bool,
) -> Result<Vec<u8>, PdfError> {
    let count = source.page_count();
    if pages.is_empty() || pages.iter().any(|page| *page == 0 || *page > count) {
        return Err(PdfError::InvalidPages("no such page".into()));
    }
    let mut document = source.document.clone();
    let dropped: Vec<u32> = (1..=count).filter(|page| !pages.contains(page)).collect();
    document.delete_pages(&dropped);
    document.prune_objects();
    save(
        document,
        source.protection.as_ref().filter(|_| keep_protection),
    )
}

/// The document without `pages`.
pub fn delete_pages(
    source: &PdfSource,
    pages: &[u32],
    keep_protection: bool,
) -> Result<Vec<u8>, PdfError> {
    let kept: Vec<u32> = (1..=source.page_count())
        .filter(|page| !pages.contains(page))
        .collect();
    if kept.is_empty() {
        return Err(PdfError::InvalidPages("no page would be left".into()));
    }
    extract_pages(source, &kept, keep_protection)
}

/// The document with the pages of `arrangement`, `(page, extra clockwise degrees)`, in that
/// order. Pages not listed are left out; none may be listed twice.
pub fn arrange_pages(
    source: &PdfSource,
    arrangement: &[(u32, u16)],
    keep_protection: bool,
) -> Result<Vec<u8>, PdfError> {
    let invalid = |reason: &str| PdfError::InvalidPages(reason.to_owned());
    let unreadable = |error: lopdf::Error| PdfError::Unreadable(error.to_string());
    let mut document = source.document.clone();
    let ids = document.get_pages();
    let mut listed = std::collections::BTreeSet::new();
    let mut pages = Vec::with_capacity(arrangement.len());
    for (number, degrees) in arrangement {
        let id = *ids.get(number).ok_or_else(|| invalid("no such page"))?;
        if !listed.insert(*number) {
            return Err(invalid("a page is listed twice"));
        }
        if !matches!(degrees, 0 | 90 | 180 | 270) {
            return Err(invalid("rotation must be a quarter turn"));
        }
        // Read before the page tree is rebuilt.
        let attributes: Vec<(&[u8], Object)> = INHERITED
            .iter()
            .filter_map(|key| Some((*key, inherited(&document, id, key)?)))
            .collect();
        pages.push((id, attributes, *degrees));
    }
    if pages.is_empty() {
        return Err(invalid("no page would be left"));
    }
    let dropped: Vec<u32> = ids
        .keys()
        .copied()
        .filter(|number| !listed.contains(number))
        .collect();
    document.delete_pages(&dropped);
    let root = document
        .catalog()
        .and_then(|catalog| catalog.get(b"Pages"))
        .and_then(Object::as_reference)
        .map_err(unreadable)?;
    let mut kids = Vec::with_capacity(pages.len());
    for (id, attributes, degrees) in pages {
        let page = document
            .get_object_mut(id)
            .and_then(Object::as_dict_mut)
            .map_err(unreadable)?;
        for (key, value) in attributes {
            page.set(key, value);
        }
        if degrees != 0 {
            let current = page.get(b"Rotate").and_then(Object::as_i64).unwrap_or(0);
            page.set("Rotate", (current + i64::from(degrees)).rem_euclid(360));
        }
        page.set("Parent", root);
        kids.push(Object::Reference(id));
    }
    let count = i64::try_from(kids.len()).unwrap_or(i64::MAX);
    let tree = document
        .get_object_mut(root)
        .and_then(Object::as_dict_mut)
        .map_err(unreadable)?;
    tree.set("Kids", kids);
    tree.set("Count", count);
    // Drops the page tree's former inner nodes.
    document.prune_objects();
    save(
        document,
        source.protection.as_ref().filter(|_| keep_protection),
    )
}

/// The value of an attribute the page has itself or inherits from the page tree.
fn inherited(document: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut id = page;
    // The page tree is shallow; the bound only guards against a cycle.
    for _ in 0..64 {
        let dictionary = document.get_dictionary(id).ok()?;
        if let Ok(value) = dictionary.get(key) {
            return Some(value.clone());
        }
        id = dictionary.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

/// Turns `pages` (all when empty) clockwise by a multiple of 90 degrees.
pub fn rotate_pages(
    source: &PdfSource,
    pages: &[u32],
    degrees: i64,
    keep_protection: bool,
) -> Result<Vec<u8>, PdfError> {
    if degrees % 90 != 0 {
        return Err(PdfError::InvalidPages(
            "rotation must be a quarter turn".into(),
        ));
    }
    let mut document = source.document.clone();
    let ids = document.get_pages();
    if pages.iter().any(|page| !ids.contains_key(page)) {
        return Err(PdfError::InvalidPages("no such page".into()));
    }
    for (number, id) in ids {
        if !pages.is_empty() && !pages.contains(&number) {
            continue;
        }
        let current = inherited(&document, id, b"Rotate")
            .and_then(|value| value.as_i64().ok())
            .unwrap_or(0);
        let page = document
            .get_object_mut(id)
            .and_then(Object::as_dict_mut)
            .map_err(|error| PdfError::Unreadable(error.to_string()))?;
        page.set("Rotate", (current + degrees).rem_euclid(360));
    }
    save(
        document,
        source.protection.as_ref().filter(|_| keep_protection),
    )
}

fn text_string(text: &str) -> Object {
    let bytes = if text.is_ascii() {
        text.as_bytes().to_vec()
    } else {
        std::iter::once(0xFEFF)
            .chain(text.encode_utf16())
            .flat_map(u16::to_be_bytes)
            .collect()
    };
    Object::String(bytes, lopdf::StringFormat::Literal)
}

/// The first and last top-level outline items of a document.
fn outline_ends(document: &Document) -> Option<(ObjectId, ObjectId)> {
    let outlines = document.catalog().ok()?.get(b"Outlines").ok()?;
    let (_, outlines) = document.dereference(outlines).ok()?;
    let outlines = outlines.as_dict().ok()?;
    Some((
        outlines.get(b"First").ok()?.as_reference().ok()?,
        outlines.get(b"Last").ok()?.as_reference().ok()?,
    ))
}

/// Joins the documents in order. Each source gets a bookmark with its title, holding the source's
/// own bookmarks. The result takes the protection of the first protected source.
pub fn merge_pdfs(
    sources: Vec<(String, PdfSource)>,
    keep_protection: bool,
) -> Result<Vec<u8>, PdfError> {
    let mut merged = Document::with_version("1.7");
    let pages_id = merged.new_object_id();
    let outlines_id = merged.new_object_id();
    let mut kids = Vec::new();
    let mut items: Vec<(ObjectId, Dictionary)> = Vec::new();
    let mut protection = None;
    let mut next_id = merged.max_id + 1;
    for (title, mut source) in sources {
        if protection.is_none()
            && let Some(state) = source.protection.take()
        {
            // Up to AES-128 the key is derived from the file identifier, so it goes with it.
            let identifier = source.document.trailer.get(b"ID").ok().cloned();
            protection = Some((state, identifier));
        }
        source.document.renumber_objects_with(next_id);
        next_id = source.document.max_id + 1;
        let document = source.document;
        let pages: Vec<ObjectId> = document.get_pages().into_values().collect();
        let Some(first_page) = pages.first().copied() else {
            continue;
        };
        let attributes: Vec<Vec<(&[u8], Object)>> = pages
            .iter()
            .map(|page| {
                INHERITED
                    .iter()
                    .filter_map(|key| Some((*key, inherited(&document, *page, key)?)))
                    .collect()
            })
            .collect();
        let children = outline_ends(&document);
        merged.objects.extend(document.objects);
        for (page, attributes) in pages.iter().zip(attributes) {
            let dictionary = merged
                .get_object_mut(*page)
                .and_then(Object::as_dict_mut)
                .map_err(|error| PdfError::Unreadable(error.to_string()))?;
            for (key, value) in attributes {
                dictionary.set(key, value);
            }
            dictionary.set("Parent", pages_id);
            kids.push(Object::Reference(*page));
        }
        let item_id = (next_id, 0);
        next_id += 1;
        let mut item = dictionary! {
            "Title" => text_string(&title),
            "Parent" => outlines_id,
            "Dest" => vec![first_page.into(), "Fit".into()],
        };
        if let Some((first, last)) = children {
            let mut child = Some(first);
            let mut count = 0_i64;
            while let Some(id) = child.filter(|_| count < 10_000) {
                let Ok(dictionary) = merged.get_object_mut(id).and_then(Object::as_dict_mut) else {
                    break;
                };
                dictionary.set("Parent", item_id);
                count += 1;
                child = dictionary
                    .get(b"Next")
                    .ok()
                    .and_then(|next| next.as_reference().ok());
            }
            item.set("First", first);
            item.set("Last", last);
            // Negative: the source's bookmarks start folded.
            item.set("Count", -count);
        }
        items.push((item_id, item));
    }
    if kids.is_empty() {
        return Err(PdfError::InvalidPages("there is no page to join".into()));
    }
    let ids: Vec<ObjectId> = items.iter().map(|(id, _)| *id).collect();
    for (index, (id, mut item)) in items.into_iter().enumerate() {
        if let Some(previous) = index.checked_sub(1) {
            item.set("Prev", ids[previous]);
        }
        if let Some(next) = ids.get(index + 1) {
            item.set("Next", *next);
        }
        merged.objects.insert(id, Object::Dictionary(item));
    }
    let count = i64::try_from(kids.len()).unwrap_or(i64::MAX);
    merged.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }),
    );
    merged.objects.insert(
        outlines_id,
        Object::Dictionary(dictionary! {
            "Type" => "Outlines",
            "First" => ids[0],
            "Last" => ids[ids.len() - 1],
            "Count" => i64::try_from(ids.len()).unwrap_or(i64::MAX),
        }),
    );
    let catalog = merged.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
        "Outlines" => outlines_id,
    });
    merged.trailer.set("Root", catalog);
    merged.max_id = merged
        .objects
        .keys()
        .map(|(number, _)| *number)
        .max()
        .unwrap_or(0);
    // Drops the sources' own catalogues and page tree nodes.
    merged.prune_objects();
    merged.renumber_objects();
    // Encryption needs a file identifier.
    let (protection, identifier) = match protection.filter(|_| keep_protection) {
        Some((state, identifier)) => (Some(state), identifier),
        None => (None, None),
    };
    let identifier = identifier.unwrap_or_else(|| {
        let own = Object::string_literal(format!("procyon-{count}-{}", merged.max_id));
        vec![own.clone(), own].into()
    });
    merged.trailer.set("ID", identifier);
    save(merged, protection.as_ref())
}

/// Page size for pictures turned into pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PageSize {
    /// The picture's own size, at 96 pixels per inch.
    #[default]
    Fit,
    /// ISO A4, turned to suit the picture.
    A4,
    /// US Letter, turned to suit the picture.
    Letter,
}

/// The matrix that puts the unit image square into `(x, y, width, height)` as the EXIF
/// orientation says it must be seen.
fn placement(orientation: u8, x: f32, y: f32, width: f32, height: f32) -> [f32; 6] {
    let (right, top) = (x + width, y + height);
    match orientation {
        2 => [-width, 0.0, 0.0, height, right, y],
        3 => [-width, 0.0, 0.0, -height, right, top],
        4 => [width, 0.0, 0.0, -height, x, top],
        5 => [0.0, -height, -width, 0.0, right, top],
        6 => [0.0, -height, width, 0.0, x, top],
        7 => [0.0, height, width, 0.0, x, y],
        8 => [0.0, height, -width, 0.0, right, y],
        _ => [width, 0.0, 0.0, height, x, y],
    }
}

struct EmbeddedPicture {
    stream: Stream,
    icc: Option<Vec<u8>>,
    components: i64,
    width: u32,
    height: u32,
    orientation: u8,
}

fn picture(bytes: &[u8]) -> Result<EmbeddedPicture, PdfError> {
    let failed = |error: image::ImageError| PdfError::Picture(error.to_string());
    let format = image::guess_format(bytes).map_err(failed)?;
    let mut decoder = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(failed)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PICTURE_PIXELS {
        return Err(PdfError::Picture("the picture is too large".into()));
    }
    let orientation = decoder
        .orientation()
        .map(|orientation| orientation.to_exif())
        .unwrap_or(1);
    let icc = match format {
        ImageFormat::Tiff => crate::color::tiff_profile(&mut Cursor::new(bytes)),
        _ => decoder.icc_profile().map_err(failed)?,
    };
    let color = decoder.color_type();
    let original = decoder.original_color_type();
    let jpeg_as_is = format == ImageFormat::Jpeg
        && matches!(color, image::ColorType::L8 | image::ColorType::Rgb8)
        && !matches!(original, image::ExtendedColorType::Cmyk8);
    let (data, filter, components, icc) = if jpeg_as_is {
        // A JPEG goes in byte for byte; nothing is decoded or lost.
        let components = if color == image::ColorType::L8 { 1 } else { 3 };
        (bytes.to_vec(), "DCTDecode", components, icc)
    } else {
        let decoded = DynamicImage::from_decoder(decoder).map_err(failed)?;
        // Transparency is shown on white paper.
        let rgba = decoded.to_rgba8();
        let rgb: Vec<u8> = rgba
            .pixels()
            .flat_map(|pixel| {
                let [red, green, blue, alpha] = pixel.0;
                [red, green, blue].map(|channel| {
                    let alpha = u16::from(alpha);
                    let blended = u16::from(channel) * alpha + 255 * (255 - alpha);
                    u8::try_from(blended / 255).unwrap_or(u8::MAX)
                })
            })
            .collect();
        let icc = icc.filter(|_| matches!(color, image::ColorType::Rgb8 | image::ColorType::Rgba8));
        (rgb, "", 3, icc)
    };
    let mut stream = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => i64::from(width),
            "Height" => i64::from(height),
            "BitsPerComponent" => 8,
        },
        data,
    );
    if filter.is_empty() {
        stream
            .compress()
            .map_err(|error| PdfError::Write(error.to_string()))?;
    } else {
        stream.dict.set("Filter", filter);
        stream.allows_compression = false;
    }
    Ok(EmbeddedPicture {
        stream,
        icc,
        components,
        width,
        height,
        orientation,
    })
}

/// Whether [`images_to_pdf`] can put this picture on a page.
pub fn check_picture(bytes: &[u8]) -> Result<(), PdfError> {
    picture(bytes).map(drop)
}

/// A PDF with one page per picture, seen the way its EXIF orientation says.
pub fn images_to_pdf<'a>(
    pictures: impl IntoIterator<Item = &'a [u8]>,
    size: PageSize,
) -> Result<Vec<u8>, PdfError> {
    let write = |error: lopdf::Error| PdfError::Write(error.to_string());
    let mut document = Document::with_version("1.7");
    let pages_id = document.new_object_id();
    let mut kids = Vec::new();
    for bytes in pictures {
        let mut embedded = picture(bytes)?;
        let device = if embedded.components == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        match embedded.icc.take() {
            Some(profile) => {
                let mut profile = Stream::new(
                    dictionary! { "N" => embedded.components, "Alternate" => device },
                    profile,
                );
                profile.compress().map_err(write)?;
                let profile = document.add_object(profile);
                embedded
                    .stream
                    .dict
                    .set("ColorSpace", vec!["ICCBased".into(), profile.into()]);
            }
            None => embedded.stream.dict.set("ColorSpace", device),
        }
        let turned = embedded.orientation >= 5;
        let (seen_width, seen_height) = if turned {
            (embedded.height as f32, embedded.width as f32)
        } else {
            (embedded.width as f32, embedded.height as f32)
        };
        let paper = match size {
            PageSize::Fit => None,
            PageSize::A4 => Some((595.0_f32, 842.0_f32)),
            PageSize::Letter => Some((612.0, 792.0)),
        };
        let (page_width, page_height) = match paper {
            None => (seen_width * 0.75, seen_height * 0.75),
            Some((short, long)) if seen_width > seen_height => (long, short),
            Some(portrait) => portrait,
        };
        let scale = (page_width / seen_width).min(page_height / seen_height);
        let (width, height) = (seen_width * scale, seen_height * scale);
        let matrix = placement(
            embedded.orientation,
            (page_width - width) / 2.0,
            (page_height - height) / 2.0,
            width,
            height,
        );
        let image = document.add_object(embedded.stream);
        let content = Content {
            operations: vec![
                Operation::new("q", vec![]),
                Operation::new("cm", matrix.map(Object::Real).to_vec()),
                Operation::new("Do", vec!["Im0".into()]),
                Operation::new("Q", vec![]),
            ],
        };
        let content = document.add_object(Stream::new(
            dictionary! {},
            content.encode().map_err(write)?,
        ));
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![
                0.into(), 0.into(), Object::Real(page_width), Object::Real(page_height),
            ],
            "Contents" => content,
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
        });
        kids.push(Object::Reference(page));
    }
    if kids.is_empty() {
        return Err(PdfError::InvalidPages("there is no picture".into()));
    }
    let count = i64::try_from(kids.len()).unwrap_or(i64::MAX);
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }),
    );
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    document.trailer.set("Root", catalog);
    save(document, None)
}

/// How hard to shrink embedded pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Compression {
    /// Longest side of an embedded picture, in pixels.
    pub max_dimension: u32,
    /// JPEG quality, 1 to 100.
    pub quality: u8,
}

/// Components of a colour space that a JPEG can stand in for.
fn plain_components(document: &Document, space: &Object) -> Option<i64> {
    let (_, space) = document.dereference(space).ok()?;
    match space {
        Object::Name(name) if name == b"DeviceRGB" => Some(3),
        Object::Name(name) if name == b"DeviceGray" => Some(1),
        Object::Array(parts) => {
            if parts.first()?.as_name().ok()? != b"ICCBased" {
                return None;
            }
            let (_, profile) = document.dereference(parts.get(1)?).ok()?;
            let components = profile
                .as_stream()
                .ok()?
                .dict
                .get(b"N")
                .ok()?
                .as_i64()
                .ok()?;
            matches!(components, 1 | 3).then_some(components)
        }
        _ => None,
    }
}

/// A smaller JPEG for one image stream, or `None` to leave it as it is.
fn shrink(document: &Document, stream: &Stream, level: Compression) -> Option<Stream> {
    let dictionary = &stream.dict;
    let integer = |key: &[u8]| dictionary.get(key).ok()?.as_i64().ok();
    if dictionary.get(b"Subtype").ok()?.as_name().ok()? != b"Image"
        || integer(b"BitsPerComponent")? != 8
        || dictionary.has(b"ImageMask")
        || dictionary.has(b"Mask")
        || dictionary.has(b"Decode")
    {
        return None;
    }
    let components = plain_components(document, dictionary.get(b"ColorSpace").ok()?)?;
    let width = u32::try_from(integer(b"Width")?).ok()?;
    let height = u32::try_from(integer(b"Height")?).ok()?;
    if u64::from(width) * u64::from(height) > MAX_PICTURE_PIXELS {
        return None;
    }
    let filters = stream.filters().unwrap_or_default();
    let image = match filters.as_slice() {
        [b"DCTDecode"] => {
            let decoder = JpegDecoder::new(Cursor::new(&stream.content)).ok()?;
            DynamicImage::from_decoder(decoder).ok()?
        }
        [] | [b"FlateDecode"] => {
            let data = if filters.is_empty() {
                stream.content.clone()
            } else {
                stream.decompressed_content().ok()?
            };
            let expected = usize::try_from(u64::from(width) * u64::from(height)).ok()?
                * usize::try_from(components).ok()?;
            if data.len() != expected {
                return None;
            }
            if components == 1 {
                DynamicImage::ImageLuma8(image::GrayImage::from_raw(width, height, data)?)
            } else {
                DynamicImage::ImageRgb8(image::RgbImage::from_raw(width, height, data)?)
            }
        }
        _ => return None,
    };
    let image = if image.width().max(image.height()) > level.max_dimension {
        image.resize(
            level.max_dimension,
            level.max_dimension,
            FilterType::Lanczos3,
        )
    } else {
        image
    };
    let image = if components == 1 {
        DynamicImage::ImageLuma8(image.into_luma8())
    } else {
        DynamicImage::ImageRgb8(image.into_rgb8())
    };
    let mut bytes = Vec::new();
    image
        .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, level.quality))
        .ok()?;
    // Re-encoding loses detail, so it has to be worth it.
    if bytes.len() >= stream.content.len() / 10 * 9 {
        return None;
    }
    let mut dictionary = dictionary.clone();
    dictionary.set("Width", i64::from(image.width()));
    dictionary.set("Height", i64::from(image.height()));
    dictionary.set("Filter", "DCTDecode");
    dictionary.remove(b"DecodeParms");
    let mut smaller = Stream::new(dictionary, bytes);
    smaller.allows_compression = false;
    Some(smaller)
}

/// Shrinks embedded pictures and packs the remaining streams. Text and vector art are kept.
pub fn compress_pdf(
    source: &PdfSource,
    level: Compression,
    keep_protection: bool,
) -> Result<Vec<u8>, PdfError> {
    let mut document = source.document.clone();
    let smaller: Vec<(ObjectId, Stream)> = document
        .objects
        .iter()
        .filter_map(|(id, object)| Some((*id, shrink(&document, object.as_stream().ok()?, level)?)))
        .collect();
    for (id, stream) in smaller {
        document.objects.insert(id, Object::Stream(stream));
    }
    document.prune_objects();
    document.compress();
    let protection = source.protection.as_ref().filter(|_| keep_protection);
    let original = {
        let mut bytes = Vec::new();
        source
            .document
            .clone()
            .save_to(&mut bytes)
            .map_err(|error| PdfError::Write(error.to_string()))?;
        bytes.len()
    };
    let compressed = save(document, protection)?;
    if compressed.len() >= original / 100 * 95 {
        return Err(PdfError::NoGain);
    }
    Ok(compressed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document with one page per label, each page showing its label.
    fn document(labels: &[&str]) -> Vec<u8> {
        let mut document = Document::with_version("1.7");
        let pages_id = document.new_object_id();
        let font = document.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        });
        let kids: Vec<Object> = labels
            .iter()
            .map(|label| {
                let content = format!("BT /F1 12 Tf 10 10 Td ({label}) Tj ET");
                let content =
                    document.add_object(Stream::new(dictionary! {}, content.into_bytes()));
                document
                    .add_object(dictionary! {
                        "Type" => "Page", "Parent" => pages_id, "Contents" => content,
                    })
                    .into()
            })
            .collect();
        let count = i64::try_from(kids.len()).expect("count");
        // MediaBox and Resources are inherited from the tree, as many writers do.
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => kids, "Count" => count,
                "MediaBox" => vec![0.into(), 0.into(), 200.into(), 100.into()],
                "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
            }),
        );
        let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        document.trailer.set("Root", catalog);
        let id = Object::string_literal("fixture");
        document.trailer.set("ID", vec![id.clone(), id]);
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).expect("save");
        bytes
    }

    fn texts(bytes: &[u8]) -> Vec<String> {
        let document = Document::load_mem(bytes).expect("readable");
        document
            .get_pages()
            .keys()
            .map(|page| {
                document
                    .extract_text(&[*page])
                    .expect("text")
                    .trim()
                    .to_owned()
            })
            .collect()
    }

    fn source(labels: &[&str]) -> PdfSource {
        load_pdf(&document(labels), None).expect("load")
    }

    #[test]
    fn ranges_name_one_group_per_part() {
        assert_eq!(
            parse_page_ranges("1-3, 5, 8-", 9).expect("ranges"),
            vec![vec![1, 2, 3], vec![5], vec![8, 9]]
        );
        for bad in ["", "0", "4-2", "10", "a", "1-10"] {
            assert!(parse_page_ranges(bad, 9).is_err(), "{bad}");
        }
        assert_eq!(every_n_pages(5, 2), vec![vec![1, 2], vec![3, 4], vec![5]]);
    }

    #[test]
    fn merge_keeps_page_order_and_text_and_bookmarks_each_source() {
        let merged = merge_pdfs(
            vec![
                ("first".into(), source(&["one", "two"])),
                ("zwöite".into(), source(&["three"])),
            ],
            true,
        )
        .expect("merge");

        assert_eq!(texts(&merged), vec!["one", "two", "three"]);
        let document = Document::load_mem(&merged).expect("readable");
        let (first, last) = outline_ends(&document).expect("bookmarks");
        assert_ne!(first, last);
    }

    #[test]
    fn arranging_reorders_drops_and_turns_pages() {
        let source = source(&["a", "b", "c"]);

        let arranged = arrange_pages(&source, &[(3, 0), (1, 90)], true).expect("arrange");

        assert_eq!(texts(&arranged), vec!["c", "a"]);
        let document = Document::load_mem(&arranged).expect("readable");
        let rotation: Vec<i64> = document
            .get_pages()
            .values()
            .map(|id| {
                inherited(&document, *id, b"Rotate")
                    .and_then(|value| value.as_i64().ok())
                    .unwrap_or(0)
            })
            .collect();
        assert_eq!(rotation, vec![0, 90]);
        // What the pages inherited from the tree travels with them.
        assert_eq!(media_box(&arranged).len(), 2);
        for bad in [&[][..], &[(4, 0)], &[(0, 0)], &[(1, 0), (1, 0)], &[(1, 45)]] {
            assert!(arrange_pages(&source, bad, true).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn arranging_keeps_protection_unless_asked_not_to() {
        let source = load_pdf(&protected(&["a", "b"]), Some("secret")).expect("opens");

        let kept = arrange_pages(&source, &[(2, 0), (1, 0)], true).expect("arrange");
        let removed = arrange_pages(&source, &[(2, 0), (1, 0)], false).expect("arrange");

        assert_eq!(
            load_pdf(&kept, None).unwrap_err(),
            PdfError::PasswordRequired
        );
        assert_eq!(texts(&removed), vec!["b", "a"]);
    }

    #[test]
    fn extract_and_delete_keep_the_other_pages() {
        let source = source(&["a", "b", "c", "d"]);

        let extracted = extract_pages(&source, &[3, 1], true).expect("extract");
        let deleted = delete_pages(&source, &[1, 2], true).expect("delete");

        assert_eq!(texts(&extracted), vec!["a", "c"]);
        assert_eq!(texts(&deleted), vec!["c", "d"]);
        assert!(delete_pages(&source, &[1, 2, 3, 4], true).is_err());
    }

    #[test]
    fn rotation_adds_to_what_the_page_has() {
        let source = source(&["a", "b"]);
        let once = rotate_pages(&source, &[2], 270, true).expect("rotate");

        let twice =
            rotate_pages(&load_pdf(&once, None).expect("load"), &[], 180, true).expect("rotate");

        let document = Document::load_mem(&twice).expect("readable");
        let rotation: Vec<i64> = document
            .get_pages()
            .values()
            .map(|id| {
                inherited(&document, *id, b"Rotate")
                    .and_then(|value| value.as_i64().ok())
                    .expect("rotate")
            })
            .collect();
        assert_eq!(rotation, vec![180, 90]);
    }

    fn protected(labels: &[&str]) -> Vec<u8> {
        let mut plain = Document::load_mem(&document(labels)).expect("load");
        let state = EncryptionState::try_from(lopdf::EncryptionVersion::V2 {
            document: &plain,
            owner_password: "owner",
            user_password: "secret",
            key_length: 128,
            permissions: lopdf::Permissions::all(),
        })
        .expect("state");
        plain.encrypt(&state).expect("encrypt");
        let mut bytes = Vec::new();
        plain.save_to(&mut bytes).expect("save");
        bytes
    }

    #[test]
    fn a_protected_file_needs_its_password_and_stays_protected() {
        let bytes = protected(&["a", "b"]);

        assert_eq!(
            load_pdf(&bytes, None).unwrap_err(),
            PdfError::PasswordRequired
        );
        assert_eq!(
            load_pdf(&bytes, Some("wrong")).unwrap_err(),
            PdfError::PasswordRequired
        );
        let source = load_pdf(&bytes, Some("secret")).expect("opens");
        let kept = extract_pages(&source, &[1], true).expect("extract");
        assert_eq!(
            load_pdf(&kept, None).unwrap_err(),
            PdfError::PasswordRequired
        );
        assert_eq!(
            load_pdf(&kept, Some("secret")).expect("opens").page_count(),
            1
        );
        let removed = extract_pages(&source, &[2], false).expect("extract");
        assert_eq!(texts(&removed), vec!["b"]);
    }

    #[test]
    fn a_protected_merge_still_needs_its_password() {
        use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
        use std::{collections::BTreeMap, sync::Arc};

        let plain = Document::load_mem(&document(&["a"])).expect("load");
        let filters = |filter: Arc<dyn CryptFilter>| BTreeMap::from([(b"StdCF".to_vec(), filter)]);
        let permissions = lopdf::Permissions::all();
        let versions = [
            (
                "RC4",
                lopdf::EncryptionVersion::V2 {
                    document: &plain,
                    owner_password: "owner",
                    user_password: "secret",
                    key_length: 128,
                    permissions,
                },
            ),
            (
                "AES-128",
                lopdf::EncryptionVersion::V4 {
                    document: &plain,
                    encrypt_metadata: true,
                    crypt_filters: filters(Arc::new(Aes128CryptFilter)),
                    stream_filter: b"StdCF".to_vec(),
                    string_filter: b"StdCF".to_vec(),
                    owner_password: "owner",
                    user_password: "secret",
                    permissions,
                },
            ),
            (
                "AES-256",
                lopdf::EncryptionVersion::V5 {
                    encrypt_metadata: true,
                    crypt_filters: filters(Arc::new(Aes256CryptFilter)),
                    file_encryption_key: &[7; 32],
                    stream_filter: b"StdCF".to_vec(),
                    string_filter: b"StdCF".to_vec(),
                    owner_password: "owner",
                    user_password: "secret",
                    permissions,
                },
            ),
        ];
        for (label, version) in versions {
            let mut locked = plain.clone();
            let state = EncryptionState::try_from(version).expect("state");
            locked.encrypt(&state).expect("encrypt");
            let mut bytes = Vec::new();
            locked.save_to(&mut bytes).expect("save");
            let protected = load_pdf(&bytes, Some("secret")).expect(label);

            let merged = merge_pdfs(
                vec![
                    ("open".into(), source(&["open"])),
                    ("locked".into(), protected),
                ],
                true,
            )
            .expect(label);

            assert_eq!(
                load_pdf(&merged, None).unwrap_err(),
                PdfError::PasswordRequired,
                "{label}"
            );
            let reopened = load_pdf(&merged, Some("secret")).expect(label);
            let document = &reopened.document;
            let text: Vec<String> = document
                .get_pages()
                .keys()
                .map(|page| document.extract_text(&[*page]).expect(label).trim().into())
                .collect();
            assert_eq!(text, ["open", "a"], "{label}");
        }
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut state = 7_u32;
        let pixels = image::RgbImage::from_fn(width, height, |_, _| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            image::Rgb(state.to_be_bytes()[..3].try_into().expect("three"))
        });
        let mut bytes = Vec::new();
        pixels
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .expect("encode");
        bytes
    }

    fn media_box(bytes: &[u8]) -> Vec<(f32, f32)> {
        let document = Document::load_mem(bytes).expect("readable");
        document
            .get_pages()
            .values()
            .map(|id| {
                let area = inherited(&document, *id, b"MediaBox").expect("box");
                let area = area.as_array().expect("array");
                (
                    area[2].as_float().expect("width"),
                    area[3].as_float().expect("height"),
                )
            })
            .collect()
    }

    #[test]
    fn pictures_become_one_page_each_turned_to_suit_the_paper() {
        let (wide, tall) = (png(40, 20), png(20, 40));
        let pictures = [wide.as_slice(), tall.as_slice()];

        let fitted = images_to_pdf(pictures, PageSize::Fit).expect("fit");
        let paged = images_to_pdf(pictures, PageSize::A4).expect("a4");

        assert_eq!(media_box(&fitted), vec![(30.0, 15.0), (15.0, 30.0)]);
        assert_eq!(media_box(&paged), vec![(842.0, 595.0), (595.0, 842.0)]);
    }

    #[test]
    fn an_orientation_of_six_puts_the_stored_top_left_at_the_top_right() {
        let [a, b, c, d, e, f] = placement(6, 0.0, 0.0, 20.0, 40.0);

        // The stored top left is (0, 1) in the image's unit square.
        let (x, y) = (a * 0.0 + c * 1.0 + e, b * 0.0 + d * 1.0 + f);

        assert_eq!((x, y), (20.0, 40.0));
    }

    #[test]
    fn compression_shrinks_embedded_pictures_and_says_when_it_cannot() {
        let picture = png(600, 400);
        let large = images_to_pdf([picture.as_slice()], PageSize::A4).expect("pdf");
        let level = Compression {
            max_dimension: 200,
            quality: 60,
        };

        let small =
            compress_pdf(&load_pdf(&large, None).expect("load"), level, true).expect("compress");

        assert!(
            small.len() < large.len() / 4,
            "{} {}",
            small.len(),
            large.len()
        );
        assert_eq!(media_box(&small), vec![(842.0, 595.0)]);
        let again = compress_pdf(&load_pdf(&small, None).expect("load"), level, true);
        assert_eq!(again.unwrap_err(), PdfError::NoGain);
    }
}
