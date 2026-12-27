//! The first-page image of a PDF read through ranges (task 0500).
//!
//! [`crate::generate_pdf_thumbnail`] needs the whole file. Here only the cross-reference data at
//! the end, the objects on the way to page 1 and its largest image are read. Each object's bytes
//! are handed to `lopdf` as a one-object document, so its parser does the parsing.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{self, Read, Seek, SeekFrom};

use lopdf::{Dictionary, Document, Object, ObjectStream, Stream};

use crate::pdf::{PdfImageParts, thumbnail_of_image};
use crate::thumbnail::{GeneratedThumbnail, ThumbnailError, ThumbnailSize};

const TAIL_BYTES: u64 = 2048;
const CHUNK_BYTES: u64 = 4096;
const MAX_XREF_BYTES: u64 = 8 * 1024 * 1024;
const MAX_XREF_SECTIONS: usize = 32;
const MAX_OBJECT_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DICTIONARY_BYTES: u64 = 256 * 1024;
const MAX_PAGE_TREE_DEPTH: usize = 32;
const MAX_IMAGES_EXAMINED: usize = 32;

#[derive(Debug, Clone, Copy)]
enum Location {
    /// At this byte offset in the file.
    Offset(u64),
    /// Inside the object stream with this object number.
    InStream(u32),
}

/// Why a partial read gave no thumbnail.
#[derive(Debug)]
pub enum PartialPdfError {
    /// The document was understood and has nothing to show: reading all of it would not help.
    NoImage,
    /// The structure is one this reader does not handle (damaged, encrypted, ...): a full read
    /// may still work.
    Unreadable,
}

impl From<io::Error> for PartialPdfError {
    fn from(_: io::Error) -> Self {
        Self::Unreadable
    }
}

impl From<lopdf::Error> for PartialPdfError {
    fn from(_: lopdf::Error) -> Self {
        Self::Unreadable
    }
}

struct PartialPdf<R> {
    reader: R,
    length: u64,
    objects: BTreeMap<u32, Location>,
    /// Every offset something starts at, so an object ends where the next thing begins.
    boundaries: BTreeSet<u64>,
    root: Option<u32>,
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

fn number_at(bytes: &[u8]) -> Option<u64> {
    let text: String = bytes
        .iter()
        .skip_while(|byte| byte.is_ascii_whitespace())
        .take_while(|byte| byte.is_ascii_digit())
        .map(|&byte| char::from(byte))
        .collect();
    text.parse().ok()
}

/// The number an `n g obj` header starts with.
fn object_number(raw: &[u8]) -> Result<u32, PartialPdfError> {
    number_at(raw)
        .and_then(|number| u32::try_from(number).ok())
        .ok_or(PartialPdfError::Unreadable)
}

/// Loads `objects` (each starting at its `n g obj`) as a document of their own.
fn parse_objects(objects: &[&[u8]]) -> Result<Document, PartialPdfError> {
    let mut file = b"%PDF-1.7\n".to_vec();
    let mut table = String::from("xref\n0 1\n0000000000 65535 f \n");
    let mut size = 1;
    for raw in objects {
        let number = object_number(raw)?;
        size = size.max(number.saturating_add(1));
        table.push_str(&format!("{number} 1\n{:010} 00000 n \n", file.len()));
        file.extend_from_slice(raw);
        file.push(b'\n');
    }
    let start = file.len();
    file.extend_from_slice(table.as_bytes());
    file.extend_from_slice(
        format!("trailer\n<< /Size {size} >>\nstartxref\n{start}\n%%EOF\n").as_bytes(),
    );
    Ok(Document::load_mem(&file)?)
}

fn only_object(document: &Document, number: u32) -> Result<Object, PartialPdfError> {
    document
        .objects
        .iter()
        .find(|((id, _), _)| *id == number)
        .map(|(_, object)| object.clone())
        .ok_or(PartialPdfError::Unreadable)
}

fn dictionary_of(object: &Object) -> Option<&Dictionary> {
    match object {
        Object::Dictionary(dictionary) => Some(dictionary),
        Object::Stream(stream) => Some(&stream.dict),
        _ => None,
    }
}

impl<R: Read + Seek> PartialPdf<R> {
    fn read(&mut self, offset: u64, length: u64) -> Result<Vec<u8>, PartialPdfError> {
        self.reader.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        (&mut self.reader).take(length).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Bytes from `offset` in growing steps until `done` accepts them.
    fn read_until(
        &mut self,
        offset: u64,
        limit: u64,
        done: impl Fn(&[u8]) -> bool,
    ) -> Result<Vec<u8>, PartialPdfError> {
        let mut length = CHUNK_BYTES.min(limit);
        loop {
            let bytes = self.read(offset, length)?;
            if done(&bytes) {
                return Ok(bytes);
            }
            if length >= limit || offset + length >= self.length {
                return Err(PartialPdfError::Unreadable);
            }
            length = (length * 4).min(limit);
        }
    }

    fn open(mut reader: R) -> Result<Self, PartialPdfError> {
        let length = reader.seek(SeekFrom::End(0))?;
        let mut pdf = Self {
            reader,
            length,
            objects: BTreeMap::new(),
            boundaries: BTreeSet::new(),
            root: None,
        };
        let tail = pdf.read(length.saturating_sub(TAIL_BYTES), TAIL_BYTES)?;
        let at = rfind(&tail, b"startxref").ok_or(PartialPdfError::Unreadable)?;
        let first = number_at(&tail[at + b"startxref".len()..]);
        let mut pending = vec![first.ok_or(PartialPdfError::Unreadable)?];
        let mut seen = HashSet::new();
        // Newest section first; an entry already known is not replaced by an older one.
        while let Some(offset) = pending.pop() {
            if seen.len() >= MAX_XREF_SECTIONS || offset >= length || !seen.insert(offset) {
                continue;
            }
            pdf.boundaries.insert(offset);
            let head = pdf.read(offset, 16)?;
            let trailer = if head.trim_ascii_start().starts_with(b"xref") {
                pdf.classic_section(offset)?
            } else {
                pdf.stream_section(offset)?
            };
            if trailer.has(b"Encrypt") {
                return Err(PartialPdfError::Unreadable);
            }
            if pdf.root.is_none() {
                pdf.root = trailer
                    .get(b"Root")
                    .and_then(Object::as_reference)
                    .ok()
                    .map(|id| id.0);
            }
            for key in [&b"Prev"[..], b"XRefStm"] {
                if let Ok(next) = trailer.get(key).and_then(Object::as_i64)
                    && let Ok(next) = u64::try_from(next)
                {
                    pending.push(next);
                }
            }
        }
        Ok(pdf)
    }

    /// An `xref` table and its trailer dictionary.
    fn classic_section(&mut self, offset: u64) -> Result<Dictionary, PartialPdfError> {
        let bytes = self.read_until(offset, MAX_XREF_BYTES, |bytes| {
            find(bytes, b"trailer").is_some_and(|at| find(&bytes[at..], b"startxref").is_some())
        })?;
        let at = find(&bytes, b"trailer").ok_or(PartialPdfError::Unreadable)?;
        let table = String::from_utf8_lossy(&bytes[..at]);
        let mut words = table.split_ascii_whitespace().skip(1);
        while let (Some(first), Some(count)) = (words.next(), words.next()) {
            let (Ok(first), Ok(count)) = (first.parse::<u32>(), count.parse::<u32>()) else {
                return Err(PartialPdfError::Unreadable);
            };
            for index in 0..count {
                let (Some(position), Some(_), Some(kind)) =
                    (words.next(), words.next(), words.next())
                else {
                    return Err(PartialPdfError::Unreadable);
                };
                let number = first.saturating_add(index);
                let Ok(position) = position.parse::<u64>() else {
                    return Err(PartialPdfError::Unreadable);
                };
                if kind == "n" && position > 0 {
                    self.boundaries.insert(position);
                    self.objects
                        .entry(number)
                        .or_insert(Location::Offset(position));
                }
            }
        }
        let rest = &bytes[at + b"trailer".len()..];
        let end = find(rest, b"startxref").ok_or(PartialPdfError::Unreadable)?;
        let mut object = b"1 0 obj\n".to_vec();
        object.extend_from_slice(&rest[..end]);
        object.extend_from_slice(b"\nendobj");
        let document = parse_objects(&[&object])?;
        dictionary_of(&only_object(&document, 1)?)
            .cloned()
            .ok_or(PartialPdfError::Unreadable)
    }

    /// A cross-reference stream; its dictionary doubles as the trailer.
    fn stream_section(&mut self, offset: u64) -> Result<Dictionary, PartialPdfError> {
        let bytes = self.read_until(offset, MAX_XREF_BYTES, |bytes| {
            find(bytes, b"endstream").is_some_and(|at| find(&bytes[at..], b"endobj").is_some())
        })?;
        let end = find(&bytes, b"endstream").ok_or(PartialPdfError::Unreadable)?;
        let close = find(&bytes[end..], b"endobj").ok_or(PartialPdfError::Unreadable)?;
        let raw = &bytes[..end + close + b"endobj".len()];
        let number = object_number(raw)?;
        let Object::Stream(stream) = only_object(&parse_objects(&[raw])?, number)? else {
            return Err(PartialPdfError::Unreadable);
        };
        let integers = |key: &[u8]| -> Option<Vec<u64>> {
            stream
                .dict
                .get(key)
                .and_then(Object::as_array)
                .ok()?
                .iter()
                .map(|value| u64::try_from(value.as_i64().ok()?).ok())
                .collect()
        };
        let widths = integers(b"W").ok_or(PartialPdfError::Unreadable)?;
        let &[kind_width, second_width, third_width] = widths.as_slice() else {
            return Err(PartialPdfError::Unreadable);
        };
        if widths.iter().any(|width| *width > 8) || second_width == 0 {
            return Err(PartialPdfError::Unreadable);
        }
        let size = stream.dict.get(b"Size").and_then(Object::as_i64)?;
        let index =
            integers(b"Index").unwrap_or_else(|| vec![0, u64::try_from(size).unwrap_or_default()]);
        let data = if stream.dict.has(b"Filter") {
            stream.decompressed_content_with_limit(MAX_XREF_BYTES as usize)?
        } else {
            stream.content.clone()
        };
        let row_width = (kind_width + second_width + third_width) as usize;
        let mut rows = data.chunks_exact(row_width);
        let value = |bytes: &[u8]| {
            bytes
                .iter()
                .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte))
        };
        for pair in index.as_chunks::<2>().0 {
            for (step, row) in (0..pair[1]).zip(rows.by_ref()) {
                let number = u32::try_from(pair[0].saturating_add(step))
                    .map_err(|_| PartialPdfError::Unreadable)?;
                let (kind, rest) = row.split_at(kind_width as usize);
                let second = value(&rest[..second_width as usize]);
                match if kind.is_empty() { 1 } else { value(kind) } {
                    1 if second > 0 => {
                        self.boundaries.insert(second);
                        self.objects
                            .entry(number)
                            .or_insert(Location::Offset(second));
                    }
                    2 => {
                        if let Ok(container) = u32::try_from(second) {
                            self.objects
                                .entry(number)
                                .or_insert(Location::InStream(container));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(stream.dict)
    }

    /// Where the object at `offset` ends: at the next known start, or the end of the file.
    fn end_of(&self, offset: u64) -> u64 {
        self.boundaries
            .range(offset + 1..)
            .next()
            .copied()
            .unwrap_or(self.length)
    }

    /// The bytes of the object at `offset`, up to and including its last `endobj`.
    fn raw_object(&mut self, offset: u64) -> Result<Vec<u8>, PartialPdfError> {
        let length = self.end_of(offset).saturating_sub(offset);
        if length > MAX_OBJECT_BYTES {
            return Err(PartialPdfError::Unreadable);
        }
        let mut bytes = self.read(offset, length)?;
        let end = rfind(&bytes, b"endobj").ok_or(PartialPdfError::Unreadable)?;
        bytes.truncate(end + b"endobj".len());
        Ok(bytes)
    }

    fn location(&self, number: u32) -> Result<Location, PartialPdfError> {
        self.objects
            .get(&number)
            .copied()
            .ok_or(PartialPdfError::Unreadable)
    }

    /// Object `number`, with the data when it is a stream.
    fn object(&mut self, number: u32) -> Result<Object, PartialPdfError> {
        match self.location(number)? {
            Location::Offset(offset) => {
                let raw = self.raw_object(offset)?;
                let document = parse_objects(&[&raw])?;
                let parsed = only_object(&document, number)?;
                // A stream whose length is another object needs that one beside it.
                let Some(length) = dictionary_of(&parsed)
                    .and_then(|dictionary| dictionary.get(b"Length").ok())
                    .and_then(|length| length.as_reference().ok())
                else {
                    return Ok(parsed);
                };
                let Location::Offset(at) = self.location(length.0)? else {
                    return Err(PartialPdfError::Unreadable);
                };
                let extra = self.raw_object(at)?;
                only_object(&parse_objects(&[&raw, &extra])?, number)
            }
            Location::InStream(container) => {
                let Location::Offset(_) = self.location(container)? else {
                    return Err(PartialPdfError::Unreadable);
                };
                let Object::Stream(stream) = self.object(container)? else {
                    return Err(PartialPdfError::Unreadable);
                };
                ObjectStream::new_with_limit(&stream, Some(MAX_XREF_BYTES as usize))?
                    .objects
                    .into_iter()
                    .find(|((id, _), _)| *id == number)
                    .map(|(_, object)| object)
                    .ok_or(PartialPdfError::Unreadable)
            }
        }
    }

    /// The dictionary of object `number` without reading a stream's data.
    fn dictionary(&mut self, number: u32) -> Result<Dictionary, PartialPdfError> {
        let Location::Offset(offset) = self.location(number)? else {
            // Streams cannot live in object streams, so this is a plain dictionary.
            return dictionary_of(&self.object(number)?)
                .cloned()
                .ok_or(PartialPdfError::Unreadable);
        };
        let limit = self
            .end_of(offset)
            .saturating_sub(offset)
            .min(MAX_DICTIONARY_BYTES);
        let mut head = self.read_until(offset, limit, |bytes| {
            bytes.len() as u64 >= limit
                || find(bytes, b"stream").is_some()
                || find(bytes, b"endobj").is_some()
        })?;
        if let Some(at) = find(&head, b"stream").or_else(|| find(&head, b"endobj")) {
            head.truncate(at);
        }
        head.extend_from_slice(b"\nendobj");
        dictionary_of(&only_object(&parse_objects(&[&head])?, number)?)
            .cloned()
            .ok_or(PartialPdfError::Unreadable)
    }

    /// `value` as a dictionary, following one reference.
    fn resolve_dictionary(&mut self, value: &Object) -> Result<Dictionary, PartialPdfError> {
        match value {
            Object::Reference(id) => self.dictionary(id.0),
            other => dictionary_of(other)
                .cloned()
                .ok_or(PartialPdfError::Unreadable),
        }
    }

    /// The resources page 1 sees: its own, or those inherited down the page tree.
    fn first_page_resources(&mut self) -> Result<Option<Dictionary>, PartialPdfError> {
        let root = self.root.ok_or(PartialPdfError::Unreadable)?;
        let catalog = self.dictionary(root)?;
        let mut node = self.resolve_dictionary(catalog.get(b"Pages")?)?;
        let mut resources = None;
        for _ in 0..MAX_PAGE_TREE_DEPTH {
            if let Ok(found) = node.get(b"Resources") {
                resources = Some(self.resolve_dictionary(&found.clone())?);
            }
            let Ok(kids) = node.get(b"Kids") else {
                return Ok(resources);
            };
            let kids = match kids {
                Object::Reference(id) => self.object(id.0)?,
                other => other.clone(),
            };
            let first = kids
                .as_array()?
                .first()
                .ok_or(PartialPdfError::NoImage)?
                .clone();
            node = self.resolve_dictionary(&first)?;
        }
        Err(PartialPdfError::Unreadable)
    }

    /// The image with the most pixels among page 1's resources.
    fn largest_image(&mut self) -> Result<Stream, PartialPdfError> {
        let resources = self
            .first_page_resources()?
            .ok_or(PartialPdfError::NoImage)?;
        let Ok(objects) = resources.get(b"XObject") else {
            return Err(PartialPdfError::NoImage);
        };
        let objects = self.resolve_dictionary(&objects.clone())?;
        let mut largest: Option<(i64, u32)> = None;
        for (_, value) in objects.iter().take(MAX_IMAGES_EXAMINED) {
            let Ok(id) = value.as_reference() else {
                continue;
            };
            let dictionary = self.dictionary(id.0)?;
            let is_image = dictionary
                .get(b"Subtype")
                .and_then(Object::as_name)
                .is_ok_and(|name| name == b"Image");
            if !is_image {
                continue;
            }
            let side = |key: &[u8]| dictionary.get(key).and_then(Object::as_i64).unwrap_or(0);
            let pixels = side(b"Width").saturating_mul(side(b"Height"));
            if largest.is_none_or(|(most, _)| pixels > most) {
                largest = Some((pixels, id.0));
            }
        }
        let (_, number) = largest.ok_or(PartialPdfError::NoImage)?;
        match self.object(number)? {
            Object::Stream(stream) => Ok(stream),
            _ => Err(PartialPdfError::Unreadable),
        }
    }
}

/// The thumbnail of the largest image on page 1, reading only what leads to it.
pub fn generate_pdf_thumbnail_from<R: Read + Seek>(
    reader: R,
    size: ThumbnailSize,
) -> Result<GeneratedThumbnail, PartialPdfError> {
    let stream = PartialPdf::open(reader)?.largest_image()?;
    let parts = PdfImageParts::from_stream(&stream).ok_or(PartialPdfError::Unreadable)?;
    thumbnail_of_image(&parts, size).map_err(|error| match error {
        ThumbnailError::UnsupportedFormat => PartialPdfError::NoImage,
        _ => PartialPdfError::Unreadable,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use lopdf::{SaveOptions, dictionary};

    use super::*;

    /// Counts the bytes handed out, as a remote range reader would fetch them.
    struct Counting {
        inner: Cursor<Vec<u8>>,
        read: std::rc::Rc<std::cell::Cell<u64>>,
    }

    impl Read for Counting {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = self.inner.read(buffer)?;
            self.read.set(self.read.get() + count as u64);
            Ok(count)
        }
    }

    impl Seek for Counting {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.inner.seek(to)
        }
    }

    fn jpeg() -> Vec<u8> {
        let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            120,
            60,
            image::Rgb([200, 10, 10]),
        ));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .expect("encode");
        bytes
    }

    /// A two-page document whose second page carries 4 MB that a first-page read never needs.
    fn document(with_image: bool) -> Document {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let image_id = doc.add_object(Object::Stream(Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => 120,
                "Height" => 60,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8,
                "Filter" => "DCTDecode",
            },
            jpeg(),
        )));
        let resources = if with_image {
            dictionary! { "XObject" => dictionary! { "Im1" => image_id } }
        } else {
            dictionary! {}
        };
        let resources_id = doc.add_object(resources);
        let first = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id,
        });
        let filler = doc.add_object(Stream::new(dictionary! {}, vec![b'x'; 4 * 1024 * 1024]));
        let second = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => filler,
        });
        // Resources on the tree node, so page 1 inherits them.
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![first.into(), second.into()],
                "Count" => 2,
                "Resources" => resources_id,
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        doc
    }

    fn generate(bytes: Vec<u8>) -> (Result<GeneratedThumbnail, PartialPdfError>, u64) {
        let read = std::rc::Rc::default();
        let reader = Counting {
            inner: Cursor::new(bytes),
            read: std::rc::Rc::clone(&read),
        };
        let generated = generate_pdf_thumbnail_from(reader, ThumbnailSize::Small);
        (generated, read.get())
    }

    fn assert_red(generated: GeneratedThumbnail) {
        let image = image::load_from_memory(&generated.bytes)
            .expect("decode")
            .to_rgb8();
        assert!(image.get_pixel(5, 5).0[0] > 150);
    }

    #[test]
    fn reads_only_what_leads_to_the_first_page_image_with_a_classic_xref() {
        let mut bytes = Vec::new();
        document(true).save_to(&mut bytes).expect("save");

        let (generated, read) = generate(bytes);

        assert_red(generated.expect("a thumbnail"));
        assert!(read < 100_000, "read {read} bytes");
    }

    #[test]
    fn follows_cross_reference_and_object_streams() {
        let mut bytes = Vec::new();
        document(true)
            .save_with_options(
                &mut bytes,
                SaveOptions::builder()
                    .use_object_streams(true)
                    .use_xref_streams(true)
                    .build(),
            )
            .expect("save");
        assert!(
            find(&bytes, b"/ObjStm").is_some(),
            "fixture has object streams"
        );

        let (generated, read) = generate(bytes);

        assert_red(generated.expect("a thumbnail"));
        assert!(read < 100_000, "read {read} bytes");
    }

    #[test]
    fn a_page_without_an_image_is_told_apart_from_a_document_it_cannot_read() {
        let mut bytes = Vec::new();
        document(false).save_to(&mut bytes).expect("save");
        assert!(matches!(generate(bytes).0, Err(PartialPdfError::NoImage)));
        for junk in [&b"not a pdf"[..], &b"%PDF-1.5\nstartxref\n99999\n%%EOF"[..]] {
            assert!(generate(junk.to_vec()).0.is_err());
        }
    }
}
