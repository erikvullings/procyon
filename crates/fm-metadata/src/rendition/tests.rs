use image::{Rgb, RgbImage};

use super::*;
use crate::heif::heif_with_jpeg_for_tests;
use crate::psd::psd_for_tests;
use crate::raw_preview::{cr3_with_full_size_for_tests, tiff_with_previews_for_tests};

fn jpeg(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let image = RgbImage::from_pixel(width, height, Rgb(rgb));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .expect("encode");
    bytes
}

fn render(file: &[u8], extension: &str, max_edge: Option<u32>) -> DynamicImage {
    let bytes = render_rendition(
        Cursor::new(file),
        extension,
        max_edge,
        RenditionFormat::Jpeg,
    )
    .expect("a rendition");
    image::load_from_memory(&bytes).expect("decode")
}

fn size(image: &DynamicImage) -> (u32, u32) {
    (image.width(), image.height())
}

#[test]
fn a_16_bit_tiff_comes_out_in_full_or_screen_size() {
    let file = tiff_16_bit_for_tests(300, 200);
    let full = render(&file, "TIF", None);
    assert_eq!(size(&full), (300, 200));
    let [red, green, blue] = full.to_rgb8().get_pixel(10, 10).0;
    assert!(red.abs_diff(200) < 4 && green.abs_diff(100) < 4 && blue.abs_diff(50) < 4);
    assert_eq!(size(&render(&file, "tiff", Some(150))), (150, 100));
    assert_eq!(size(&render(&file, "tiff", Some(4000))), (300, 200));
}

#[test]
fn a_cmyk_tiff_is_converted_and_turned_upright() {
    let image = render(&cmyk_tiff_for_tests(64, 32, 6), "tif", None);
    assert_eq!(size(&image), (32, 64));
    let [red, green, blue] = image.to_rgb8().get_pixel(5, 5).0;
    assert!(red < 10 && green > 245 && blue > 245);
}

#[test]
fn a_dng_gives_its_largest_preview_in_full_size() {
    let file = tiff_with_previews_for_tests(
        &jpeg(160, 120, [255, 0, 0]),
        &jpeg(1024, 768, [0, 0, 255]),
        6,
    );
    let full = render(&file, "dng", None);
    assert_eq!(size(&full), (768, 1024));
    assert!(full.to_rgb8().get_pixel(5, 5).0[2] > 200);
    assert_eq!(size(&render(&file, "dng", Some(512))), (384, 512));
}

#[test]
fn a_cr3_gives_the_full_size_jpeg_of_its_track() {
    let file = cr3_with_full_size_for_tests(
        &jpeg(160, 120, [255, 0, 0]),
        &jpeg(640, 480, [255, 0, 0]),
        &jpeg(2000, 1500, [0, 255, 0]),
    );
    let full = render(&file, "cr3", None);
    assert_eq!(size(&full), (2000, 1500));
    assert!(full.to_rgb8().get_pixel(5, 5).0[1] > 200);
}

#[test]
fn a_psd_and_a_heif_with_a_jpeg_render() {
    let psd = psd_for_tests(600, 300, [200, 30, 10], true);
    assert_eq!(size(&render(&psd, "psd", None)), (600, 300));
    assert_eq!(size(&render(&psd, "psd", Some(100))), (100, 50));
    let heif = heif_with_jpeg_for_tests(&jpeg(320, 240, [1, 2, 200]), false, 1);
    assert_eq!(size(&render(&heif, "heic", None)), (240, 320));
}

#[test]
fn every_format_encodes_and_transparency_survives_a_jpeg_request() {
    let file = tiff_16_bit_for_tests(8, 8);
    for (format, magic) in [
        (RenditionFormat::Jpeg, &[0xFF, 0xD8][..]),
        (RenditionFormat::Png, b"\x89PNG"),
        (RenditionFormat::Webp, b"RIFF"),
    ] {
        let bytes = render_rendition(Cursor::new(&file), "tif", None, format).expect("a rendition");
        assert!(bytes.starts_with(magic), "{format:?}");
    }
    let clear = image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 0]));
    let mut png = Vec::new();
    clear
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .expect("encode");
    let out = render_picture(&png, None, RenditionFormat::Jpeg).expect("a rendition");
    assert!(out.starts_with(b"\x89PNG"));
}

#[test]
fn hostile_or_foreign_files_are_unsupported() {
    let huge = {
        let mut file = cmyk_tiff_for_tests(4, 4, 1);
        file.truncate(40);
        file
    };
    for extension in RENDITION_EXTENSIONS {
        for file in [&b"II*\0\x08\0\0\0"[..], b"junk", &huge] {
            assert!(
                render_rendition(Cursor::new(file), extension, None, RenditionFormat::Jpeg)
                    .is_err(),
                "{extension}"
            );
        }
    }
    assert!(!is_rendition_extension("exe"));
    assert_eq!(fitting_edge(200_000, 1000, None), Some(MAX_RENDITION_EDGE));
    let edge = fitting_edge(14_000, 14_000, None).expect("too many pixels");
    assert!(u64::from(edge) * u64::from(edge) <= MAX_RENDITION_PIXELS);
}

#[test]
fn a_tiff_in_a_wide_gamut_is_shown_in_srgb() {
    let profile = moxcms::ColorProfile::new_display_p3()
        .encode()
        .expect("profile");
    let mut tiff = Vec::new();
    let mut cursor = Cursor::new(&mut tiff);
    let mut encoder = image::codecs::tiff::TiffEncoder::new(&mut cursor);
    image::ImageEncoder::set_icc_profile(&mut encoder, profile).expect("icc");
    DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        4,
        4,
        image::Rgb([200, 100, 50]),
    ))
    .write_with_encoder(encoder)
    .expect("encode");

    let shown = raster(Cursor::new(tiff), None)
        .expect("decodes")
        .into_rgb8();

    assert!(shown.get_pixel(1, 1).0[0] > 205);
}
