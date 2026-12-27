//! Quick Look thumbnails of the formats the pure-Rust decoders cannot draw (task 0501).
//! The fixtures were written by macOS's own `sips` and `textutil` from generated content.

#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};

use fm_platform::PlatformAdapter as _;
use fm_platform_macos::MacosPlatformAdapter;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Quick Look starts its generators on demand, so a cold, busy machine gets a second chance.
fn thumbnail(path: &Path) -> Vec<u8> {
    let adapter = MacosPlatformAdapter::new();
    let mut result = adapter.thumbnail(path, 128);
    for _ in 0..2 {
        if result.is_ok() {
            break;
        }
        result = adapter.thumbnail(path, 128);
    }
    result.unwrap_or_else(|error| panic!("no thumbnail for {}: {error}", path.display()))
}

/// Width and height from a PNG's header.
fn png_size(png: &[u8]) -> (u32, u32) {
    assert!(png.starts_with(b"\x89PNG"), "not a PNG");
    let field = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().expect("four bytes"));
    (field(16), field(20))
}

/// A one-page PDF holding only text, so there is no embedded picture to extract.
fn text_pdf() -> Vec<u8> {
    let content = "BT /F1 24 Tf 20 150 Td (Quarterly report) Tj ET";
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R\
         /Resources<</Font<</F1 5 0 R>>>>>>"
            .to_owned(),
        format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    let mut pdf = "%PDF-1.4\n".to_owned();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
    }
    let table = pdf.len();
    pdf.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n",
        objects.len() + 1
    ));
    pdf.into_bytes()
}

#[test]
fn heic_and_avif_pictures_keep_their_shape() {
    for name in ["two-colour.heic", "two-colour.avif"] {
        let (width, height) = png_size(&thumbnail(&fixture(name)));
        assert!(width <= 128 && width > height, "{name}: {width}x{height}");
    }
}

#[test]
fn a_text_pdf_page_is_rendered() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("report.pdf");
    std::fs::write(&path, text_pdf()).expect("write");
    let (width, height) = png_size(&thumbnail(&path));
    assert!(width <= 128 && height <= 128 && width > 0);
}

#[test]
fn an_office_document_is_rendered() {
    let (width, height) = png_size(&thumbnail(&fixture("report.docx")));
    assert!(width <= 128 && height <= 128 && width > 0);
}

#[test]
fn a_file_without_a_generator_or_that_is_not_there_is_an_error() {
    let folder = tempfile::tempdir().expect("folder");
    let unknown = folder.path().join("data.fm-unknown");
    std::fs::write(&unknown, [0_u8, 159, 146, 150]).expect("write");
    let adapter = MacosPlatformAdapter::new();
    assert!(adapter.thumbnail(&unknown, 128).is_err());
    assert!(
        adapter
            .thumbnail(&folder.path().join("missing.heic"), 128)
            .is_err()
    );
}

/// Viewer renditions (task 0502) ask for the largest edge there is and expect the picture's own
/// size, not an enlargement of it.
#[test]
fn a_huge_size_request_gives_the_picture_at_its_own_size() {
    let adapter = MacosPlatformAdapter::new();
    let path = fixture("two-colour.heic");
    let png = adapter
        .thumbnail(&path, 16_384)
        .or_else(|_| adapter.thumbnail(&path, 16_384))
        .expect("a full-size picture");
    assert_eq!(png_size(&png), (96, 64));
}
