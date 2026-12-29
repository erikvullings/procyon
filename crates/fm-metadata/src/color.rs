//! Converting decoded pixels to sRGB with the source's ICC profile (task 0502), using `moxcms`
//! (pure Rust, already in the tree through `image`).
//!
//! A profile that cannot be read or does not match the pixels is ignored: the picture is then
//! shown as if it were sRGB, which is what a decoder without colour management would do.

use std::io::{Read, Seek, SeekFrom};

use image::{DynamicImage, GrayImage, ImageBuffer, RgbImage, RgbaImage};
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformOptions};

/// Largest ICC profile parsed; real ones are a few MiB at the very most.
pub(crate) const MAX_ICC_BYTES: usize = 4 * 1024 * 1024;

fn profile(icc: Option<&[u8]>, space: DataColorSpace) -> Option<ColorProfile> {
    let icc = icc.filter(|icc| icc.len() <= MAX_ICC_BYTES)?;
    let profile = ColorProfile::new_from_slice(icc).ok()?;
    (profile.color_space == space).then_some(profile)
}

/// The ICC profile of a TIFF, leaving `reader` where it was. `image`'s own TIFF decoder no longer
/// finds it once limits are set on it, which `into_decoder` does.
pub(crate) fn tiff_profile<R: Read + Seek>(reader: &mut R) -> Option<Vec<u8>> {
    let start = reader.stream_position().ok()?;
    let found = tiff::decoder::Decoder::new(&mut *reader)
        .ok()
        .and_then(|mut decoder| decoder.get_tag_u8_vec(tiff::tags::Tag::IccProfile).ok())
        .filter(|profile| profile.len() <= MAX_ICC_BYTES);
    reader.seek(SeekFrom::Start(start)).ok()?;
    found
}

/// `source` pixels of `layout` in `profile`, as `length` bytes of sRGB in `destination` layout.
fn transform(
    profile: &ColorProfile,
    source: &[u8],
    layout: Layout,
    destination: Layout,
    length: usize,
) -> Option<Vec<u8>> {
    let transform = profile
        .create_transform_8bit(
            layout,
            &ColorProfile::new_srgb(),
            destination,
            TransformOptions::default(),
        )
        .ok()?;
    let mut out = vec![0; length];
    transform.transform(source, &mut out).ok()?;
    Some(out)
}

/// `image` as 8 bits per channel sRGB, keeping transparency.
pub(crate) fn to_srgb(image: DynamicImage, icc: Option<&[u8]>) -> DynamicImage {
    let (width, height) = (image.width(), image.height());
    let pixels = width as usize * height as usize;
    let alpha = image.color().has_alpha();
    if !image.color().has_color()
        && !alpha
        && let Some(gray) = profile(icc, DataColorSpace::Gray)
    {
        let source = image.to_luma8();
        return transform(&gray, &source, Layout::Gray, Layout::Rgb, pixels * 3)
            .and_then(|out| RgbImage::from_raw(width, height, out))
            .map_or_else(
                || DynamicImage::ImageLuma8(GrayImage::from(source)),
                DynamicImage::ImageRgb8,
            );
    }
    let rgb = profile(icc, DataColorSpace::Rgb);
    if alpha {
        let source = image.into_rgba8();
        let converted = rgb
            .and_then(|rgb| transform(&rgb, &source, Layout::Rgba, Layout::Rgba, pixels * 4))
            .and_then(|out| RgbaImage::from_raw(width, height, out));
        DynamicImage::ImageRgba8(converted.unwrap_or(source))
    } else {
        let source = image.into_rgb8();
        let converted = rgb
            .and_then(|rgb| transform(&rgb, &source, Layout::Rgb, Layout::Rgb, pixels * 3))
            .and_then(|out| RgbImage::from_raw(width, height, out));
        DynamicImage::ImageRgb8(converted.unwrap_or(source))
    }
}

/// `image` in sRGB at its own depth, or the image as it was when `icc` cannot be applied to it
/// (unreadable, or for another colour space).
pub(crate) fn convert_to_srgb(
    image: DynamicImage,
    icc: &[u8],
) -> Result<DynamicImage, DynamicImage> {
    let color = image.color();
    let deep = color.bytes_per_pixel() / color.channel_count() > 1;
    let gray = !color.has_color() && !color.has_alpha();
    let space = if gray {
        DataColorSpace::Gray
    } else {
        DataColorSpace::Rgb
    };
    // A gray picture with transparency has no gray profile that could be applied to it.
    let Some(source) = profile(Some(icc), space) else {
        return Err(image);
    };
    let converted = if deep {
        deep_to_srgb(&image, &source, gray)
    } else {
        to_srgb_checked(&image, &source, gray)
    };
    converted.ok_or(image)
}

/// Whether `icc` is a profile for the kind of pixels `image` holds.
pub(crate) fn describes(image: &DynamicImage, icc: &[u8]) -> bool {
    let space = if image.color().has_color() {
        DataColorSpace::Rgb
    } else {
        DataColorSpace::Gray
    };
    profile(Some(icc), space).is_some()
}

fn to_srgb_checked(
    image: &DynamicImage,
    source: &ColorProfile,
    gray: bool,
) -> Option<DynamicImage> {
    let (width, height) = (image.width(), image.height());
    let pixels = width as usize * height as usize;
    if gray {
        let data = image.to_luma8();
        let out = transform(source, &data, Layout::Gray, Layout::Rgb, pixels * 3)?;
        RgbImage::from_raw(width, height, out).map(DynamicImage::ImageRgb8)
    } else if image.color().has_alpha() {
        let data = image.to_rgba8();
        let out = transform(source, &data, Layout::Rgba, Layout::Rgba, pixels * 4)?;
        RgbaImage::from_raw(width, height, out).map(DynamicImage::ImageRgba8)
    } else {
        let data = image.to_rgb8();
        let out = transform(source, &data, Layout::Rgb, Layout::Rgb, pixels * 3)?;
        RgbImage::from_raw(width, height, out).map(DynamicImage::ImageRgb8)
    }
}

/// [`to_srgb_checked`] for 16 bits per channel (floating point is brought down to it).
fn deep_to_srgb(image: &DynamicImage, source: &ColorProfile, gray: bool) -> Option<DynamicImage> {
    let (width, height) = (image.width(), image.height());
    let pixels = width as usize * height as usize;
    let alpha = image.color().has_alpha();
    let (data, from, to, channels): (Vec<u16>, _, _, usize) = if gray {
        (image.to_luma16().into_raw(), Layout::Gray, Layout::Rgb, 3)
    } else if alpha {
        (image.to_rgba16().into_raw(), Layout::Rgba, Layout::Rgba, 4)
    } else {
        (image.to_rgb16().into_raw(), Layout::Rgb, Layout::Rgb, 3)
    };
    let mut out = vec![0_u16; pixels * channels];
    source
        .create_transform_16bit(
            from,
            &ColorProfile::new_srgb(),
            to,
            TransformOptions::default(),
        )
        .ok()?
        .transform(&data, &mut out)
        .ok()?;
    if alpha {
        ImageBuffer::from_raw(width, height, out).map(DynamicImage::ImageRgba16)
    } else {
        ImageBuffer::from_raw(width, height, out).map(DynamicImage::ImageRgb16)
    }
}

/// Ink amounts (C, M, Y, K in the four channels of `inks`; 0 is no ink) as sRGB.
pub(crate) fn cmyk_to_srgb(inks: &RgbaImage, icc: Option<&[u8]>) -> RgbImage {
    let (width, height) = inks.dimensions();
    let length = width as usize * height as usize * 3;
    profile(icc, DataColorSpace::Cmyk)
        // moxcms takes four ink channels in its four-channel layout.
        .and_then(|cmyk| transform(&cmyk, inks, Layout::Rgba, Layout::Rgb, length))
        .and_then(|out| RgbImage::from_raw(width, height, out))
        .unwrap_or_else(|| {
            RgbImage::from_fn(width, height, |x, y| {
                let [c, m, y, k] = inks.get_pixel(x, y).0;
                image::Rgb(
                    [c, m, y].map(|ink| (u16::from(255 - ink) * u16::from(255 - k) / 255) as u8),
                )
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(rgb: [u8; 3]) -> DynamicImage {
        DynamicImage::ImageRgb8(RgbImage::from_pixel(2, 2, image::Rgb(rgb)))
    }

    #[test]
    fn a_wide_gamut_profile_is_honoured() {
        let p3 = ColorProfile::new_display_p3().encode().expect("encode");
        let converted = to_srgb(pixel([200, 100, 50]), Some(&p3)).into_rgb8();
        // The same numbers in Display P3 are a more saturated colour than in sRGB.
        let [red, green, blue] = converted.get_pixel(0, 0).0;
        assert!(
            red > 205 && green < 100 && blue < 50,
            "{red} {green} {blue}"
        );
    }

    #[test]
    fn a_missing_broken_or_mismatched_profile_leaves_the_pixels() {
        let gray = ColorProfile::new_gray_with_gamma(1.8)
            .encode()
            .expect("encode");
        for icc in [None, Some(&b"not a profile"[..]), Some(&gray[..])] {
            let converted = to_srgb(pixel([200, 100, 50]), icc).into_rgb8();
            assert_eq!(converted.get_pixel(1, 1).0, [200, 100, 50]);
        }
    }

    #[test]
    fn inks_without_a_profile_subtract_from_white() {
        let inks = RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 0]));
        assert_eq!(cmyk_to_srgb(&inks, None).get_pixel(0, 0).0, [0, 255, 255]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_cmyk_profile_is_honoured() {
        let icc = std::fs::read("/System/Library/ColorSync/Profiles/Generic CMYK Profile.icc")
            .expect("the system CMYK profile");
        let inks = RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 0]));
        let [red, green, blue] = cmyk_to_srgb(&inks, Some(&icc)).get_pixel(0, 0).0;
        // Process cyan on paper is no pure screen cyan.
        assert!(
            red < 80 && green > 120 && green < 240 && blue > 180,
            "{red} {green} {blue}"
        );
        assert_ne!([red, green, blue], [0, 255, 255]);
    }
}
