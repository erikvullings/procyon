//! The pictures of a website icon set (task 0569), drawn from an SVG or a raster image. A picture
//! that is not square is centred on transparency, never cropped.

use std::io::Cursor;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use quick_xml::events::Event;

use crate::svg::{MAX_SVG_BYTES, rasterise_svg};

/// The sizes inside `favicon.ico`.
const ICO_SIZES: [u32; 3] = [16, 32, 48];
const PNG_FILES: [(&str, u32); 5] = [
    ("favicon-16x16.png", 16),
    ("favicon-32x32.png", 32),
    ("apple-touch-icon.png", 180),
    ("android-chrome-192x192.png", 192),
    ("android-chrome-512x512.png", 512),
];
/// The largest size drawn; every other one is scaled down from it.
const MASTER: u32 = 512;
/// Limits on a raster picture: a long thin one costs as much to resize as a huge square one.
const MAX_SIDE: u32 = 20_000;
const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;

/// One file of the set.
#[derive(Debug)]
pub struct FaviconFile {
    /// File name inside the favicon folder.
    pub name: &'static str,
    /// Its content.
    pub bytes: Vec<u8>,
}

/// Why no icon set could be made.
#[derive(Debug, thiserror::Error)]
pub enum FaviconError {
    /// Neither a readable raster picture nor a drawable SVG.
    #[error("the file is not a picture that can be turned into icons")]
    Unsupported,
    /// Text would be left out of the icons: drawing it needs the fonts it was made with.
    #[error("the drawing contains text; convert the text to paths first")]
    ContainsText,
    /// Larger than is worth drawing.
    #[error("the picture is too large")]
    TooLarge,
    /// An icon could not be written.
    #[error("cannot encode an icon: {0}")]
    Encode(#[from] image::ImageError),
}

fn decode_raster(bytes: &[u8], format: ImageFormat) -> Result<RgbaImage, FaviconError> {
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(|_| FaviconError::Unsupported)?;
    let (width, height) = decoder.dimensions();
    if width.max(height) > MAX_SIDE || decoder.total_bytes() > MAX_DECODED_BYTES {
        return Err(FaviconError::TooLarge);
    }
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| FaviconError::Unsupported)?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    Ok(picture.to_rgba8())
}

/// `picture` fitted into a transparent square of `MASTER` pixels.
fn master(picture: &RgbaImage) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let longest = u64::from(width.max(height).max(1));
    let fit = |side: u32| {
        let scaled = (u64::from(side) * u64::from(MASTER) + longest / 2) / longest;
        u32::try_from(scaled).unwrap_or(MASTER).clamp(1, MASTER)
    };
    let (width, height) = (fit(width), fit(height));
    let scaled = imageops::resize(picture, width, height, FilterType::Lanczos3);
    let mut square = RgbaImage::new(MASTER, MASTER);
    imageops::replace(
        &mut square,
        &scaled,
        i64::from((MASTER - width) / 2),
        i64::from((MASTER - height) / 2),
    );
    square
}

fn sized(master: &RgbaImage, size: u32) -> RgbaImage {
    if size == MASTER {
        master.clone()
    } else {
        imageops::resize(master, size, size, FilterType::Lanczos3)
    }
}

fn png(picture: RgbaImage) -> Result<Vec<u8>, FaviconError> {
    let mut bytes = Vec::new();
    DynamicImage::ImageRgba8(picture).write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)?;
    Ok(bytes)
}

fn ico(master: &RgbaImage) -> Result<Vec<u8>, FaviconError> {
    let frames = ICO_SIZES
        .iter()
        .map(|&size| {
            let picture = sized(master, size);
            IcoFrame::as_png(picture.as_raw(), size, size, ExtendedColorType::Rgba8)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut bytes = Vec::new();
    IcoEncoder::new(&mut bytes).encode_images(&frames)?;
    Ok(bytes)
}

/// Whether the drawing has a `text` element.
fn has_text(svg: &[u8]) -> bool {
    let mut reader = quick_xml::Reader::from_reader(svg);
    let mut buffer = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(element) | Event::Empty(element)) => {
                if element.local_name().as_ref() == "text" {
                    return true;
                }
            }
            Ok(Event::Eof) | Err(_) => return false,
            Ok(_) => {}
        }
        buffer.clear();
    }
}

/// `favicon.ico` and the PNG sizes, plus `favicon.svg` (the source itself) for a drawing.
pub fn favicon_images(source: &[u8]) -> Result<Vec<FaviconFile>, FaviconError> {
    let mut files = Vec::new();
    let picture = match image::guess_format(source) {
        Ok(format) => decode_raster(source, format)?,
        Err(_) => {
            if source.len() as u64 > MAX_SVG_BYTES {
                return Err(FaviconError::TooLarge);
            }
            let drawing = rasterise_svg(source, MASTER).ok_or(FaviconError::Unsupported)?;
            if has_text(source) {
                return Err(FaviconError::ContainsText);
            }
            files.push(FaviconFile {
                name: "favicon.svg",
                bytes: source.to_vec(),
            });
            drawing
        }
    };
    let master = master(&picture);
    files.push(FaviconFile {
        name: "favicon.ico",
        bytes: ico(&master)?,
    });
    for (name, size) in PNG_FILES {
        files.push(FaviconFile {
            name,
            bytes: png(sized(&master, size))?,
        });
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file<'a>(files: &'a [FaviconFile], name: &str) -> &'a [u8] {
        &files
            .iter()
            .find(|file| file.name == name)
            .expect("file in the set")
            .bytes
    }

    fn pixels(files: &[FaviconFile], name: &str) -> RgbaImage {
        image::load_from_memory(file(files, name))
            .expect("decode")
            .to_rgba8()
    }

    fn wide_png() -> Vec<u8> {
        png(RgbaImage::from_pixel(64, 32, image::Rgba([255, 0, 0, 255]))).expect("png")
    }

    /// The sizes listed in an `.ico` directory.
    fn ico_sizes(bytes: &[u8]) -> Vec<(u8, u8)> {
        let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
        (0..count)
            .map(|index| (bytes[6 + index * 16], bytes[7 + index * 16]))
            .collect()
    }

    #[test]
    fn a_raster_picture_gives_every_size_with_16_32_and_48_in_the_ico() {
        let files = favicon_images(&wide_png()).expect("set");

        assert_eq!(
            ico_sizes(file(&files, "favicon.ico")),
            [(16, 16), (32, 32), (48, 48)]
        );
        for (name, size) in PNG_FILES {
            assert_eq!(pixels(&files, name).dimensions(), (size, size), "{name}");
        }
        assert!(!files.iter().any(|file| file.name == "favicon.svg"));
    }

    #[test]
    fn a_wide_picture_is_padded_with_transparency_not_cropped() {
        let files = favicon_images(&wide_png()).expect("set");
        let icon = pixels(&files, "android-chrome-512x512.png");

        assert_eq!(icon.get_pixel(256, 20).0[3], 0);
        assert_eq!(icon.get_pixel(256, 492).0[3], 0);
        assert_eq!(icon.get_pixel(2, 256).0, [255, 0, 0, 255]);
        assert_eq!(icon.get_pixel(509, 256).0, [255, 0, 0, 255]);
    }

    #[test]
    fn a_drawing_is_drawn_and_kept_as_favicon_svg() {
        let drawing = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <rect width="10" height="10" fill="#00ff00"/></svg>"##;

        let files = favicon_images(drawing).expect("set");

        assert_eq!(file(&files, "favicon.svg"), drawing);
        assert_eq!(
            pixels(&files, "favicon-32x32.png").get_pixel(16, 16).0,
            [0, 255, 0, 255]
        );
    }

    #[test]
    fn a_drawing_with_text_is_refused_rather_than_drawn_without_it() {
        let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
            <rect width="10" height="10"/><text y="8">P</text></svg>"#;

        assert!(matches!(
            favicon_images(drawing),
            Err(FaviconError::ContainsText)
        ));
    }

    #[test]
    fn a_very_long_thin_picture_is_refused() {
        let line = png(RgbaImage::new(30_000, 1)).expect("png");

        assert!(matches!(favicon_images(&line), Err(FaviconError::TooLarge)));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(matches!(
            favicon_images(b"not a picture"),
            Err(FaviconError::Unsupported)
        ));
    }
}
