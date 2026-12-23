//! PDF files (feature `pdf`): their text, and a page as a picture for a model to look at, for
//! the layout, figures or a scan that the text does not give.

mod layout;
mod text;

pub use text::{PdfText, pdf_text};

use std::panic::{AssertUnwindSafe, catch_unwind};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

use crate::MAX_IMAGE_BYTES;

/// Largest PDF file that is read.
pub const MAX_PDF_BYTES: usize = 32 * 1024 * 1024;
/// The longer side of a rendered page, in pixels.
const LONG_SIDE: f32 = 1536.0;

/// One page as a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfPage {
    /// The page, as PNG.
    pub png: Vec<u8>,
    /// How many pages the file has.
    pub pages: usize,
}

/// Why a page could not be rendered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PdfError {
    /// The file is larger than [`MAX_PDF_BYTES`].
    #[error("the file is larger than {} MiB", MAX_PDF_BYTES / 1024 / 1024)]
    TooLarge,
    /// The file is not a PDF this can read (damaged, encrypted, or not a PDF).
    #[error("it cannot be read as a PDF")]
    Unreadable,
    /// The page asked for is not in the file.
    #[error("there is no page {page}: the file has {pages}")]
    NoSuchPage {
        /// The page asked for.
        page: u32,
        /// How many there are.
        pages: usize,
    },
    /// The picture of the page is larger than a tool result may hold.
    #[error("the picture of this page is too large to show")]
    PictureTooLarge,
}

/// Page `page` (the first is 1) of the PDF in `data`. This takes a while: call it off the async
/// runtime.
pub fn render_pdf_page(data: Vec<u8>, page: u32) -> Result<PdfPage, PdfError> {
    if data.len() > MAX_PDF_BYTES {
        return Err(PdfError::TooLarge);
    }
    // The file is anyone's: a panic in the renderer is its failure, not the host's.
    catch_unwind(AssertUnwindSafe(|| rendered(data, page))).unwrap_or(Err(PdfError::Unreadable))
}

fn rendered(data: Vec<u8>, page: u32) -> Result<PdfPage, PdfError> {
    let pdf = Pdf::new(data).map_err(|_| PdfError::Unreadable)?;
    let pages = pdf.pages().len();
    let missing = PdfError::NoSuchPage { page, pages };
    let index = usize::try_from(page)
        .ok()
        .and_then(|page| page.checked_sub(1))
        .ok_or_else(|| missing.clone())?;
    let shown = pdf.pages().get(index).ok_or(missing)?;
    let (width, height) = shown.render_dimensions();
    let scale = LONG_SIDE / width.max(height);
    // A page of no size, or so narrow that one side rounds to nothing.
    if !scale.is_finite() || scale <= 0.0 || width.min(height) * scale < 1.0 {
        return Err(PdfError::Unreadable);
    }
    let png = render(
        shown,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    )
    .into_png()
    .map_err(|_| PdfError::Unreadable)?;
    if png.len() > MAX_IMAGE_BYTES {
        return Err(PdfError::PictureTooLarge);
    }
    Ok(PdfPage { png, pages })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF of `pages` blank pages, without a cross-reference table, which readers rebuild.
    fn blank(pages: usize) -> Vec<u8> {
        let kids: String = (0..pages)
            .map(|page| format!("{} 0 R ", page + 3))
            .collect();
        let mut text = format!(
            "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
             2 0 obj<</Type/Pages/Count {pages}/Kids[{kids}]>>endobj\n"
        );
        for page in 0..pages {
            text.push_str(&format!(
                "{} 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]>>endobj\n",
                page + 3
            ));
        }
        text.push_str("trailer<</Root 1 0 R>>\n%%EOF\n");
        text.into_bytes()
    }

    #[test]
    fn a_page_is_rendered_as_a_picture_with_the_page_count() {
        let page = render_pdf_page(blank(2), 2).expect("a page");
        assert_eq!(page.pages, 2);
        assert!(page.png.starts_with(b"\x89PNG"));
    }

    #[test]
    fn a_missing_page_and_a_file_that_is_no_pdf_are_refused() {
        for page in [0, 3] {
            assert_eq!(
                render_pdf_page(blank(2), page),
                Err(PdfError::NoSuchPage { page, pages: 2 })
            );
        }
        assert_eq!(
            render_pdf_page(b"not a pdf".to_vec(), 1),
            Err(PdfError::Unreadable)
        );
    }
}
