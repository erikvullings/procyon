//! SVG rasterisation for thumbnails, with nothing read from outside the file.
//!
//! The source is bounded in bytes, elements and nesting, external and embedded images are not
//! loaded, and text is not drawn (that would need the system's fonts). Rendering runs on its own
//! thread with a large stack, because reference chains make the renderer recurse.

use quick_xml::events::Event;
use resvg::{tiny_skia, usvg};

use crate::thumbnail::{GeneratedThumbnail, ThumbnailError, ThumbnailSize, encode_tile};

/// Extensions rasterised here (without the leading dot, case-insensitive).
pub const SUPPORTED_SVG_EXTENSIONS: &[&str] = &["svg"];

/// Whether `extension` is a format [`generate_svg_thumbnail`] will attempt to draw.
pub fn is_supported_svg_extension(extension: &str) -> bool {
    let lower = extension.to_ascii_lowercase();
    SUPPORTED_SVG_EXTENSIONS.contains(&lower.as_str())
}

/// Largest SVG source drawn.
pub const MAX_SVG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ELEMENTS: usize = 20_000;
const MAX_DEPTH: usize = 128;
const RENDER_STACK_BYTES: usize = 64 * 1024 * 1024;

/// Whether the document is small and shallow enough to hand to the renderer.
fn within_limits(bytes: &[u8]) -> bool {
    // Compressed input would escape the size cap, and custom entities the element count.
    if bytes.starts_with(&[0x1F, 0x8B]) || bytes.windows(8).any(|window| window == b"<!ENTITY") {
        return false;
    }
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut buffer = Vec::new();
    let (mut elements, mut depth) = (0_usize, 0_usize);
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(_)) => {
                elements += 1;
                depth += 1;
            }
            Ok(Event::Empty(_)) => elements += 1,
            Ok(Event::End(_)) => depth = depth.saturating_sub(1),
            Ok(Event::Eof) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
        if elements > MAX_ELEMENTS || depth > MAX_DEPTH {
            return false;
        }
        buffer.clear();
    }
}

fn render(bytes: &[u8], max_edge: u32) -> Option<image::RgbaImage> {
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options).ok()?;
    let size = tree.size();
    let scale = max_edge as f32 / size.width().max(size.height());
    let width = (size.width() * scale).round().max(1.0) as u32;
    let height = (size.height() * scale).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let pixels = pixmap
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    image::RgbaImage::from_raw(width, height, pixels)
}

/// The thumbnail of an SVG, drawn to fit `size`.
pub fn generate_svg_thumbnail(
    bytes: &[u8],
    size: ThumbnailSize,
) -> Result<GeneratedThumbnail, ThumbnailError> {
    if bytes.len() as u64 > MAX_SVG_BYTES {
        return Err(ThumbnailError::SourceTooLarge {
            size: bytes.len() as u64,
            limit: MAX_SVG_BYTES,
        });
    }
    if !within_limits(bytes) {
        return Err(ThumbnailError::UnsupportedFormat);
    }
    let max_edge = size.max_dimension();
    let pixels = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("svg-thumbnail".into())
            .stack_size(RENDER_STACK_BYTES)
            .spawn_scoped(scope, || render(bytes, max_edge))
            .ok()?
            .join()
            .ok()?
    })
    .ok_or(ThumbnailError::UnsupportedFormat)?;
    encode_tile(&image::DynamicImage::ImageRgba8(pixels), max_edge)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">
        <rect width="10" height="10" fill="#ff0000"/></svg>"##;

    #[test]
    fn a_drawing_is_scaled_to_the_tile_and_keeps_transparency() {
        let tile =
            generate_svg_thumbnail(SQUARE.as_bytes(), ThumbnailSize::Small).expect("thumbnail");
        assert_eq!(tile.content_type, "image/png");
        let pixels = image::load_from_memory(&tile.bytes)
            .expect("decode")
            .to_rgba8();
        assert_eq!(pixels.dimensions(), (64, 32));
        assert_eq!(pixels.get_pixel(5, 5).0, [255, 0, 0, 255]);
        assert_eq!(pixels.get_pixel(60, 5).0[3], 0);
    }

    #[test]
    fn a_referenced_file_is_not_loaded() {
        let dir = tempfile::tempdir().expect("temp dir");
        let secret = dir.path().join("secret.png");
        image::RgbImage::from_pixel(8, 8, image::Rgb([0, 255, 0]))
            .save(&secret)
            .expect("write");
        let drawing = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><image href="{}" width="8" height="8"/></svg>"#,
            secret.display()
        );
        let tile =
            generate_svg_thumbnail(drawing.as_bytes(), ThumbnailSize::Small).expect("thumbnail");
        let pixels = image::load_from_memory(&tile.bytes)
            .expect("decode")
            .to_rgba8();
        assert_eq!(pixels.get_pixel(5, 5).0[3], 0, "nothing was drawn");
    }

    #[test]
    fn hostile_or_broken_documents_are_refused() {
        let deep = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg">{}{}</svg>"#,
            "<g>".repeat(100_000),
            "</g>".repeat(100_000)
        );
        let many = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg">{}</svg>"#,
            "<g/>".repeat(MAX_ELEMENTS + 1)
        );
        let entities =
            r#"<!DOCTYPE s [<!ENTITY a "aaaa">]><svg xmlns="http://www.w3.org/2000/svg"/>"#;
        for drawing in [
            deep.as_bytes(),
            many.as_bytes(),
            entities.as_bytes(),
            &[0x1F, 0x8B, 8, 0],
            b"not a drawing",
        ] {
            assert!(generate_svg_thumbnail(drawing, ThumbnailSize::Small).is_err());
        }
    }
}
