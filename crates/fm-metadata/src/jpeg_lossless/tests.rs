use std::io::Cursor;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use super::*;

const FIXTURES: [(&str, &[u8]); 5] = [
    (
        "baseline 4:2:0",
        include_bytes!("../../tests/fixtures/jpeg/baseline-420.jpg"),
    ),
    (
        "progressive 4:2:2",
        include_bytes!("../../tests/fixtures/jpeg/progressive-422.jpg"),
    ),
    (
        "restart 4:4:4",
        include_bytes!("../../tests/fixtures/jpeg/restart-444.jpg"),
    ),
    (
        "progressive odd",
        include_bytes!("../../tests/fixtures/jpeg/progressive-odd-420.jpg"),
    ),
    (
        "progressive gray",
        include_bytes!("../../tests/fixtures/jpeg/progressive-gray.jpg"),
    ),
];
/// Fixtures whose sides are whole MCUs, so every transform is lossless.
const ALIGNED: [usize; 3] = [0, 1, 2];

const ALL: [Orientation; 7] = [
    Orientation::Rotate90,
    Orientation::Rotate180,
    Orientation::Rotate270,
    Orientation::FlipHorizontal,
    Orientation::FlipVertical,
    Orientation::Rotate90FlipH,
    Orientation::Rotate270FlipH,
];

fn inverse(orientation: Orientation) -> Orientation {
    match orientation {
        Orientation::Rotate90 => Orientation::Rotate270,
        Orientation::Rotate270 => Orientation::Rotate90,
        other => other,
    }
}

fn decoded(bytes: &[u8]) -> DynamicImage {
    image::load_from_memory_with_format(bytes, ImageFormat::Jpeg).expect("decodes")
}

/// How far apart two pictures of one size are at worst.
fn difference(a: &DynamicImage, b: &DynamicImage) -> u8 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    a.to_rgb8()
        .as_raw()
        .iter()
        .zip(b.to_rgb8().as_raw())
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

#[test]
fn a_transform_and_its_inverse_give_back_the_very_same_pixels() {
    for index in ALIGNED {
        let (name, original) = FIXTURES[index];
        for orientation in ALL {
            let turned = transform(original, orientation).expect(name);
            let back = transform(&turned.bytes, inverse(orientation)).expect(name);

            assert_eq!(
                decoded(&back.bytes),
                decoded(original),
                "{name} {orientation:?}"
            );
        }
    }
}

#[test]
fn the_result_shows_the_turned_picture() {
    for index in ALIGNED {
        let (name, original) = FIXTURES[index];
        for orientation in ALL {
            let turned = transform(original, orientation).expect(name);

            let mut expected = decoded(original);
            expected.apply_orientation(orientation);
            // The inverse DCT rounds and chroma is interpolated, so not to the last bit.
            let worst = difference(&decoded(&turned.bytes), &expected);
            assert!(worst <= 24, "{name} {orientation:?}: {worst}");
        }
    }
}

#[test]
fn a_side_that_is_not_whole_blocks_may_only_stay_where_it_is() {
    let (_, odd) = FIXTURES[3];
    for orientation in [
        Orientation::Rotate90,
        Orientation::Rotate180,
        Orientation::Rotate270,
        Orientation::FlipHorizontal,
        Orientation::FlipVertical,
    ] {
        assert_eq!(
            transform(odd, orientation).map(|_| ()),
            Err(JpegError::Unaligned),
            "{orientation:?}"
        );
    }
    // Transposing mirrors nothing.
    let turned = transform(odd, Orientation::Rotate90FlipH).expect("transpose");
    assert_eq!(decoded(&turned.bytes).width(), decoded(odd).height());
}

#[test]
fn a_grayscale_picture_needs_only_8_pixel_alignment() {
    let (_, gray) = FIXTURES[4];
    let turned = transform(gray, Orientation::Rotate180).expect("48 by 32 gray");
    let back = transform(&turned.bytes, Orientation::Rotate180).expect("back");
    assert_eq!(decoded(&back.bytes), decoded(gray));
}

/// Inserts `segment` after the start marker.
fn with_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, marker]);
    out.extend(
        u16::try_from(payload.len() + 2)
            .expect("short")
            .to_be_bytes(),
    );
    out.extend_from_slice(payload);
    out.extend_from_slice(&jpeg[2..]);
    out
}

#[test]
fn other_segments_are_kept_and_the_orientation_tag_becomes_upright() {
    // Little-endian EXIF with a single orientation entry of 6.
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
    exif.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    let comment = b"kept words";
    let original = with_segment(&with_segment(FIXTURES[0].1, 0xFE, comment), 0xE1, &exif);

    let turned = transform(&original, Orientation::Rotate90).expect("turn");

    assert!(turned.bytes.windows(comment.len()).any(|w| w == comment));
    let mut decoder = ImageReader::with_format(Cursor::new(&turned.bytes), ImageFormat::Jpeg)
        .into_decoder()
        .expect("decoder");
    assert_eq!(
        decoder.orientation().expect("orientation"),
        Orientation::NoTransforms
    );
    assert!(!turned.dropped_pictures);
}

#[test]
fn pictures_after_the_end_are_dropped_and_reported() {
    let mut original = with_segment(FIXTURES[0].1, 0xE2, b"MPF\0whatever");
    original.extend_from_slice(FIXTURES[0].1);

    let turned = transform(&original, Orientation::Rotate180).expect("turn");

    assert!(turned.dropped_pictures);
    assert!(!turned.bytes.windows(4).any(|w| w == b"MPF\0"));
    assert_eq!(
        turned
            .bytes
            .windows(2)
            .filter(|w| *w == [0xFF, 0xD9])
            .count(),
        1
    );
}

#[test]
fn damaged_input_is_refused_without_panicking() {
    for (name, original) in FIXTURES {
        for length in 0..original.len() {
            let _ = transform(&original[..length], Orientation::Rotate90);
        }
        // Every byte of the headers and a stretch of the data, one at a time.
        for at in 0..original.len() {
            for value in [0x00, 0x01, 0x7F, 0xFF] {
                let mut broken = original.to_vec();
                broken[at] = value;
                let _ = transform(&broken, Orientation::Rotate90);
            }
        }
        assert!(
            transform(&original[..original.len() / 2], Orientation::Rotate90).is_err(),
            "{name}"
        );
    }
    assert_eq!(
        transform(b"not a jpeg", Orientation::Rotate90).map(|_| ()),
        Err(JpegError::Damaged)
    );
}
