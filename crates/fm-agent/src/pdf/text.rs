//! The text of a PDF. A PDF holds glyphs at places, not lines and words: those are put together
//! from where each glyph starts after the one before, in the order the file draws them.

use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, BezPath, Point, Rect};

use super::layout::{Segment, assemble};
use super::{MAX_PDF_BYTES, PdfError};

/// Most bytes of text taken from one file; pages after it are left out, with a note.
const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
/// Glyph units to an em.
const EM: f64 = 1000.0;
/// The width taken for a glyph whose font does not say.
const USUAL_ADVANCE: f32 = 500.0;

/// The text of a PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfText {
    /// Each page's text under a `--- page N ---` line; empty when no page has any.
    pub text: String,
    /// How many pages the file has.
    pub pages: usize,
}

/// The text of the PDF in `data`. This takes a while: call it off the async runtime.
pub fn pdf_text(data: Vec<u8>) -> Result<PdfText, PdfError> {
    if data.len() > MAX_PDF_BYTES {
        return Err(PdfError::TooLarge);
    }
    catch_unwind(AssertUnwindSafe(|| extracted(data))).unwrap_or(Err(PdfError::Unreadable))
}

fn extracted(data: Vec<u8>) -> Result<PdfText, PdfError> {
    let pdf = Pdf::new(data).map_err(|_| PdfError::Unreadable)?;
    let cache = InterpreterCache::new();
    let pages = pdf.pages().len();
    let mut text = String::new();
    for (index, page) in pdf.pages().iter().enumerate() {
        let (width, height) = page.render_dimensions();
        let mut context = Context::new(
            page.initial_transform(true).to_kurbo(),
            Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
            &cache,
            page.xref(),
            InterpreterSettings::default(),
        );
        let mut words = Words::default();
        interpret_page(page, &mut context, &mut words);
        let found = assemble(words.segments);
        if !found.is_empty() {
            let _ = write!(text, "--- page {} ---\n{found}\n\n", index + 1);
        }
        if text.len() > MAX_TEXT_BYTES {
            let _ = write!(text, "[The pages after page {} are left out.]", index + 1);
            break;
        }
    }
    text.truncate(text.trim_end().len());
    Ok(PdfText { text, pages })
}

/// Collects the glyphs a page draws into segments of a line.
#[derive(Default)]
struct Words {
    segments: Vec<Segment>,
}

impl Words {
    fn add(&mut self, unicode: &str, start: Point, end: Point, size: f64) {
        if let Some(last) = self.segments.last_mut() {
            let across = start.x - last.right;
            // A wide gap may be a gutter, so it ends the segment.
            if (start.y - last.y).abs() <= size * 0.5 && across >= -size && across <= size {
                if across > size * 0.15
                    && !last.text.ends_with(char::is_whitespace)
                    && !unicode.starts_with(char::is_whitespace)
                {
                    last.text.push(' ');
                }
                last.text.push_str(unicode);
                last.right = last.right.max(end.x);
                return;
            }
        }
        // A space on its own would widen nothing but the gutter it lies in.
        if !unicode.trim().is_empty() {
            self.segments.push(Segment {
                left: start.x,
                right: end.x,
                y: start.y,
                size,
                text: unicode.to_owned(),
            });
        }
    }
}

impl<'a> Device<'a> for Words {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let unicode = match glyph.as_unicode() {
                Some(BfString::Char(one)) => one.to_string(),
                Some(BfString::String(several)) => several,
                None => continue,
            };
            let advance = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width(),
                Glyph::Type3(drawn) => drawn.advance_width(),
            }
            .unwrap_or(USUAL_ADVANCE);
            let placed: Affine = props.transform * glyph.transform();
            let start = placed * Point::ZERO;
            let size = (placed * Point::new(0.0, EM)).distance(start);
            let end = placed * Point::new(f64::from(advance), 0.0);
            self.add(&unicode, start, end, size);
        }
    }

    // Only the words matter.
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-page PDF that draws `content` with Helvetica.
    fn page(content: &str) -> Vec<u8> {
        format!(
            "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
             2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n\
             3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Contents 4 0 R\
             /Resources<</Font<</F 5 0 R>>>>>>endobj\n\
             4 0 obj<</Length {}>>stream\n{content}\nendstream endobj\n\
             5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n\
             trailer<</Root 1 0 R>>\n%%EOF\n",
            content.len()
        )
        .into_bytes()
    }

    #[test]
    fn glyphs_become_words_lines_and_paragraphs() {
        // Two words placed apart without a space glyph, a next line and a paragraph further on.
        let found = pdf_text(page(
            "BT /F 12 Tf 20 250 Td (Net) Tj 30 0 Td (sales) Tj -30 -14 Td (rose.) Tj \
             0 -60 Td (Costs fell.) Tj ET",
        ))
        .expect("text");
        assert_eq!(found.pages, 1);
        assert_eq!(
            found.text,
            "--- page 1 ---\nNet sales\nrose.\n\nCosts fell."
        );
    }

    fn at(x: u32, y: u32, words: &str) -> String {
        format!("BT /F 12 Tf {x} {y} Td ({words}) Tj ET\n")
    }

    #[test]
    fn columns_drawn_across_the_page_are_read_one_at_a_time_under_a_wide_title() {
        let mut content = at(
            20,
            280,
            "A title that runs across both of the columns below it",
        );
        for (row, (left, right)) in [
            ("The left column starts", "The right column is"),
            ("and goes on for a while", "about quite other things"),
            ("until it ends just here.", "and it ends over here."),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 250 - 14 * u32::try_from(row).expect("row");
            content += &at(10, y, left);
            content += &at(160, y, right);
        }
        assert_eq!(
            pdf_text(page(&content)).expect("text").text,
            "--- page 1 ---\nA title that runs across both of the columns below it\n\n\
             The left column starts\nand goes on for a while\nuntil it ends just here.\n\n\
             The right column is\nabout quite other things\nand it ends over here."
        );
    }

    #[test]
    fn a_table_keeps_its_rows() {
        let content: String = [("Item", "EUR"), ("Rent", "900"), ("Food", "300")]
            .into_iter()
            .zip([250, 236, 222])
            .map(|((name, sum), y)| at(20, y, name) + &at(200, y, sum))
            .collect();
        assert_eq!(
            pdf_text(page(&content)).expect("text").text,
            "--- page 1 ---\nItem EUR\nRent 900\nFood 300"
        );
    }

    #[test]
    fn a_page_without_words_gives_no_text() {
        assert_eq!(pdf_text(page("10 10 50 50 re f")).expect("read").text, "");
        assert_eq!(pdf_text(b"no".to_vec()), Err(PdfError::Unreadable));
    }
}
