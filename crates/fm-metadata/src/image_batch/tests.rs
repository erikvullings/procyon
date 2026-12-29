use image::{Rgb, RgbImage};
use little_exif::exif_tag::ExifTag;
use little_exif::filetype::FileExtension;
use little_exif::metadata::Metadata;
use little_exif::rational::uR64;

use super::*;

const TURNS: [Turn; 5] = [
    Turn::Clockwise,
    Turn::Half,
    Turn::Anticlockwise,
    Turn::FlipHorizontal,
    Turn::FlipVertical,
];

/// A picture with no symmetry, so every turn and mirroring looks different.
fn picture(width: u32, height: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(width, height, |x, y| {
        Rgb([(x * 40) as u8, (y * 40) as u8, ((x + 2 * y) * 10) as u8])
    }))
}

fn jpeg_with_tags(width: u32, height: u32) -> Vec<u8> {
    let mut bytes =
        encode(&picture(width, height), OutputFormat::Jpeg, 90, None, None).expect("encode");
    let mut metadata = Metadata::new();
    metadata.set_tag(ExifTag::Copyright("(c) P".to_owned()));
    metadata.set_tag(ExifTag::Model("Camera".to_owned()));
    metadata.set_tag(ExifTag::GPSLatitudeRef("N".to_owned()));
    metadata.set_tag(ExifTag::GPSLatitude(
        [52, 5, 0]
            .map(|value| uR64 {
                nominator: value,
                denominator: 1,
            })
            .to_vec(),
    ));
    metadata
        .write_to_vec(&mut bytes, FileExtension::JPEG)
        .expect("tags");
    bytes
}

fn exif_tags(bytes: &[u8]) -> Vec<exif::Tag> {
    exif::Reader::new()
        .read_from_container(&mut Cursor::new(bytes))
        .map(|exif| exif.fields().map(|field| field.tag).collect())
        .unwrap_or_default()
}

/// The compressed picture data of a JPEG: from the first scan on.
fn scan(bytes: &[u8]) -> &[u8] {
    let at = bytes
        .windows(2)
        .position(|window| window == [0xFF, 0xDA])
        .expect("scan");
    &bytes[at..]
}

fn dimensions(bytes: &[u8]) -> (u32, u32) {
    image::load_from_memory(bytes)
        .map(|picture| (picture.width(), picture.height()))
        .expect("decodes")
}

#[test]
fn a_lossless_orientation_shows_what_turning_the_pixels_would() {
    for start in 1..=8 {
        for turn in TURNS {
            let mut by_pixels = picture(3, 2);
            by_pixels.apply_orientation(Orientation::from_exif(start).expect("start"));
            by_pixels.apply_orientation(turn_as_orientation(turn));

            let mut by_tag = picture(3, 2);
            by_tag.apply_orientation(
                Orientation::from_exif(turned_orientation(start, turn)).expect("result"),
            );

            assert_eq!(by_tag, by_pixels, "orientation {start}, {turn:?}");
        }
    }
}

#[test]
fn rotating_a_jpeg_leaves_its_picture_data_untouched() {
    let original = jpeg_with_tags(6, 4);
    let plan = ImagePlan {
        turn: Some(Turn::Clockwise),
        ..ImagePlan::default()
    };

    let result = transform_image(&original, &plan).expect("rotate");

    assert!(!result.reencoded);
    assert_eq!(scan(&result.bytes), scan(&original));
    let mut decoder = ImageReader::with_format(Cursor::new(&result.bytes), ImageFormat::Jpeg)
        .into_decoder()
        .expect("decoder");
    assert_eq!(
        decoder.orientation().expect("orientation"),
        Orientation::Rotate90
    );
}

#[test]
fn stripping_keeps_only_what_was_asked_and_the_location_is_gone() {
    let original = jpeg_with_tags(6, 4);
    let plan = ImagePlan {
        metadata: MetadataPolicy::Strip(vec![KeptField::Copyright]),
        ..ImagePlan::default()
    };

    let result = transform_image(&original, &plan).expect("strip");

    let tags = exif_tags(&result.bytes);
    assert!(tags.contains(&exif::Tag::Copyright));
    assert!(!tags.contains(&exif::Tag::Model));
    assert!(!tags.contains(&exif::Tag::GPSLatitude));
    assert_eq!(scan(&result.bytes), scan(&original));
}

#[test]
fn resizing_keeps_the_shape_and_the_metadata_but_the_location() {
    let original = jpeg_with_tags(40, 20);
    let plan = ImagePlan {
        resize: Some(Resize {
            to: ResizeTo::LongestSide(10),
            only_shrink: true,
        }),
        metadata: MetadataPolicy::RemoveLocation,
        ..ImagePlan::default()
    };

    let result = transform_image(&original, &plan).expect("resize");

    assert_eq!(dimensions(&result.bytes), (10, 5));
    let tags = exif_tags(&result.bytes);
    assert!(tags.contains(&exif::Tag::Model));
    assert!(!tags.contains(&exif::Tag::GPSLatitude));
    assert!(result.notes.contains(&ImageNote::Reencoded));
}

#[test]
fn a_converted_picture_keeps_its_camera_but_not_its_position() {
    let plan = ImagePlan {
        format: Some(OutputFormat::Webp),
        metadata: MetadataPolicy::RemoveLocation,
        ..ImagePlan::default()
    };

    let result = transform_image(&jpeg_with_tags(6, 4), &plan).expect("convert");

    let tags = exif_tags(&result.bytes);
    assert!(tags.contains(&exif::Tag::Model), "{tags:?}");
    assert!(!tags.contains(&exif::Tag::GPSLatitude));
    assert!(!result.notes.contains(&ImageNote::MetadataNotCarried));
}

#[test]
fn a_small_picture_is_not_enlarged() {
    let plan = ImagePlan {
        resize: Some(Resize {
            to: ResizeTo::Width(100),
            only_shrink: true,
        }),
        ..ImagePlan::default()
    };

    assert!(matches!(
        transform_image(&jpeg_with_tags(6, 4), &plan),
        Err(ImageBatchError::NothingToDo)
    ));
}

#[test]
fn converts_to_every_output_format() {
    let original = jpeg_with_tags(6, 4);
    for format in [OutputFormat::Png, OutputFormat::Webp, OutputFormat::Tiff] {
        let plan = ImagePlan {
            format: Some(format),
            ..ImagePlan::default()
        };

        let result = transform_image(&original, &plan).expect("convert");

        assert_eq!(result.extension, format.extension());
        assert_eq!(dimensions(&result.bytes), (6, 4), "{format:?}");
    }
}

#[test]
fn a_png_without_orientation_support_is_turned_in_the_pixels() {
    let original = encode(&picture(6, 4), OutputFormat::Png, 85, None, None).expect("encode");
    let plan = ImagePlan {
        turn: Some(Turn::Clockwise),
        ..ImagePlan::default()
    };

    let result = transform_image(&original, &plan).expect("rotate");

    assert_eq!(dimensions(&result.bytes), (4, 6));
}

#[test]
fn refuses_what_is_not_an_image_and_values_out_of_range() {
    assert!(matches!(
        transform_image(b"text", &ImagePlan::default()),
        Err(ImageBatchError::UnsupportedFormat)
    ));
    let plan = ImagePlan {
        quality: 0,
        ..ImagePlan::default()
    };
    assert!(matches!(
        transform_image(&jpeg_with_tags(6, 4), &plan),
        Err(ImageBatchError::InvalidValue)
    ));
}

#[test]
fn a_converted_jpeg_reports_captions_it_could_not_keep() {
    let plain = [0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02];
    let mut captioned = vec![0xFF, 0xD8, 0xFF, 0xED, 0x00, 0x10];
    captioned.extend_from_slice(b"Photoshop 3.0\0");
    captioned.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02]);

    assert!(!has_jpeg_text_metadata(&plain));
    assert!(has_jpeg_text_metadata(&captioned));
}

/// A JPEG of whole MCUs or not, with smooth content.
fn jpeg(width: u32, height: u32) -> Vec<u8> {
    encode(&picture(width, height), OutputFormat::Jpeg, 90, None, None).expect("encode")
}

fn turn_pixels(unaligned: UnalignedRotation) -> ImagePlan {
    ImagePlan {
        turn: Some(Turn::Clockwise),
        rotate_pixels: true,
        unaligned,
        ..ImagePlan::default()
    }
}

#[test]
fn turning_the_pixels_of_an_aligned_jpeg_costs_nothing() {
    let original = jpeg_with_tags(32, 16);
    let turned =
        transform_image(&original, &turn_pixels(UnalignedRotation::Reencode)).expect("turn");

    assert!(!turned.reencoded);
    assert_eq!(dimensions(&turned.bytes), (16, 32));
    assert!(exif_tags(&turned.bytes).contains(&exif::Tag::Model));

    let back = ImagePlan {
        turn: Some(Turn::Anticlockwise),
        ..turn_pixels(UnalignedRotation::Reencode)
    };
    let back = transform_image(&turned.bytes, &back).expect("back");
    assert_eq!(
        image::load_from_memory(&back.bytes).expect("back decodes"),
        image::load_from_memory(&original).expect("original decodes")
    );
}

#[test]
fn lossless_turning_still_strips() {
    let plan = ImagePlan {
        metadata: MetadataPolicy::Strip(vec![KeptField::Copyright]),
        ..turn_pixels(UnalignedRotation::Reencode)
    };

    let turned = transform_image(&jpeg_with_tags(32, 16), &plan).expect("turn");

    assert!(!turned.reencoded);
    let tags = exif_tags(&turned.bytes);
    assert!(tags.contains(&exif::Tag::Copyright));
    assert!(!tags.contains(&exif::Tag::GPSLatitude));
    assert!(!tags.contains(&exif::Tag::Model));
}

#[test]
fn an_unaligned_jpeg_is_re_encoded_or_only_tagged_as_chosen() {
    let original = jpeg(30, 18);

    let encoded = transform_image(&original, &turn_pixels(UnalignedRotation::Reencode)).expect("a");
    assert!(encoded.reencoded);
    assert!(encoded.notes.contains(&ImageNote::RotationReencoded));
    assert_eq!(dimensions(&encoded.bytes), (18, 30));

    let tagged =
        transform_image(&original, &turn_pixels(UnalignedRotation::OrientationTag)).expect("b");
    assert!(!tagged.reencoded);
    assert!(tagged.notes.contains(&ImageNote::OrientationOnly));
    assert_eq!(scan(&tagged.bytes), scan(&original));
}

/// A PNG in Display P3.
fn wide_gamut_png() -> Vec<u8> {
    let profile = moxcms::ColorProfile::new_display_p3()
        .encode()
        .expect("profile");
    let red = DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 8, Rgb([200, 100, 50])));
    encode(&red, OutputFormat::Png, 85, Some(profile), None).expect("encode")
}

fn profile_of(bytes: &[u8]) -> Option<Vec<u8>> {
    if image::guess_format(bytes).ok() == Some(ImageFormat::Tiff) {
        return color::tiff_profile(&mut Cursor::new(bytes));
    }
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .expect("format")
        .into_decoder()
        .expect("decoder")
        .icc_profile()
        .expect("profile")
}

#[test]
fn converting_goes_to_srgb_unless_the_profile_is_to_be_kept() {
    let original = wide_gamut_png();
    for format in [OutputFormat::Jpeg, OutputFormat::Webp, OutputFormat::Tiff] {
        let convert = ImagePlan {
            format: Some(format),
            quality: 100,
            ..ImagePlan::default()
        };

        let converted = transform_image(&original, &convert).expect("convert");
        assert_eq!(profile_of(&converted.bytes), None, "{format:?}");
        let pixel = image::load_from_memory(&converted.bytes)
            .expect("decodes")
            .into_rgb8()
            .get_pixel(4, 4)
            .0;
        assert!(pixel[0] > 205, "{format:?}: {pixel:?}");

        let keep = ImagePlan {
            color: Some(ColorHandling::Keep),
            ..convert
        };
        let kept = transform_image(&original, &keep).expect("keep");
        assert!(profile_of(&kept.bytes).is_some(), "{format:?}");
    }
}

#[test]
fn colours_alone_can_be_converted_and_a_resize_keeps_the_profile() {
    let original = wide_gamut_png();
    let srgb = ImagePlan {
        color: Some(ColorHandling::Srgb),
        ..ImagePlan::default()
    };
    let converted = transform_image(&original, &srgb).expect("srgb");
    assert_eq!(profile_of(&converted.bytes), None);

    let resize = ImagePlan {
        resize: Some(Resize {
            to: ResizeTo::Width(4),
            only_shrink: true,
        }),
        ..ImagePlan::default()
    };
    let resized = transform_image(&original, &resize).expect("resize");
    assert!(profile_of(&resized.bytes).is_some());
    // Nothing to convert, nothing to do.
    assert!(matches!(
        transform_image(&jpeg(16, 16), &srgb),
        Err(ImageBatchError::NothingToDo)
    ));
}

#[test]
fn sixteen_bits_stay_sixteen_bits_in_srgb() {
    let profile = moxcms::ColorProfile::new_display_p3()
        .encode()
        .expect("profile");
    let deep = DynamicImage::ImageRgb16(image::ImageBuffer::from_pixel(
        4,
        4,
        Rgb([40_000_u16, 20_000, 10_000]),
    ));
    let original = encode(&deep, OutputFormat::Png, 85, Some(profile), None).expect("encode");
    let srgb = ImagePlan {
        color: Some(ColorHandling::Srgb),
        ..ImagePlan::default()
    };

    let converted = transform_image(&original, &srgb).expect("srgb");

    let picture = image::load_from_memory(&converted.bytes).expect("decodes");
    assert_eq!(picture.color(), image::ColorType::Rgb16);
    assert!(picture.into_rgb16().get_pixel(1, 1).0[0] > 41_000);
}

#[test]
fn formats_without_a_codec_are_refused() {
    for format in [OutputFormat::Avif, OutputFormat::Heic] {
        let plan = ImagePlan {
            format: Some(format),
            ..ImagePlan::default()
        };
        assert!(matches!(
            transform_image(&jpeg(16, 16), &plan),
            Err(ImageBatchError::UnsupportedFormat)
        ));
    }
}

/// The profile and EXIF block an encoder was handed.
type Handed = (Option<Vec<u8>>, Option<Vec<u8>>);

/// Records what it was asked to write.
#[derive(Default)]
struct Recorder(std::cell::RefCell<Option<Handed>>);

impl ImageCodec for Recorder {
    fn supports(&self, _format: OutputFormat) -> bool {
        true
    }

    fn encode(
        &self,
        _format: OutputFormat,
        _picture: &DynamicImage,
        _quality: u8,
        profile: Option<&[u8]>,
        exif: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        *self.0.borrow_mut() = Some((profile.map(<[u8]>::to_vec), exif.map(<[u8]>::to_vec)));
        Ok(b"encoded".to_vec())
    }
}

/// The tags of a bare EXIF block.
fn block_tags(block: &[u8]) -> Vec<exif::Tag> {
    exif::Reader::new()
        .read_raw(block.to_vec())
        .map(|exif| exif.fields().map(|field| field.tag).collect())
        .unwrap_or_default()
}

#[test]
fn a_host_encoder_gets_only_what_the_policy_leaves() {
    for (metadata, has_model) in [
        (MetadataPolicy::Strip(vec![KeptField::Copyright]), false),
        (MetadataPolicy::RemoveLocation, true),
    ] {
        let recorder = Recorder::default();
        let plan = ImagePlan {
            format: Some(OutputFormat::Avif),
            metadata,
            ..ImagePlan::default()
        };

        let result = transform_image_with(&jpeg_with_tags(16, 16), &plan, &recorder).expect("avif");

        assert_eq!(result.extension, "avif");
        let (profile, exif) = recorder.0.borrow_mut().take().expect("called");
        assert_eq!(profile, None);
        let tags = block_tags(&exif.expect("exif"));
        assert!(tags.contains(&exif::Tag::Copyright), "{tags:?}");
        assert_eq!(tags.contains(&exif::Tag::Model), has_model);
        assert!(!tags.contains(&exif::Tag::GPSLatitude));
    }
}

/// A position as XMP writes it, and a title that is not one.
const XMP: &str = concat!(
    r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">"#,
    r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">"#,
    r#"<rdf:Description rdf:about="" xmlns:exif="http://ns.adobe.com/exif/1.0/" "#,
    r#"xmlns:dc="http://purl.org/dc/elements/1.1/" exif:GPSLatitude="52,5.0N">"#,
    r#"<exif:GPSLongitude>4,19.0E</exif:GPSLongitude><dc:title>Kept title</dc:title>"#,
    r#"</rdf:Description></rdf:RDF></x:xmpmeta>"#,
);

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

fn webp_with_xmp() -> Vec<u8> {
    let plain = encode(&picture(6, 4), OutputFormat::Webp, 90, None, None).expect("encode");
    let chunk = |name: &[u8], body: &[u8]| {
        let mut chunk = name.to_vec();
        chunk.extend_from_slice(&u32::try_from(body.len()).expect("size").to_le_bytes());
        chunk.extend_from_slice(body);
        chunk.resize(chunk.len() + body.len() % 2, 0);
        chunk
    };
    // XMP flag, then the canvas size minus one.
    let mut body = b"WEBP".to_vec();
    body.extend(chunk(b"VP8X", &[0x04, 0, 0, 0, 5, 0, 0, 3, 0, 0]));
    body.extend_from_slice(&plain[12..]);
    body.extend(chunk(b"XMP ", XMP.as_bytes()));
    chunk(b"RIFF", &body)
}

fn tiff_with_xmp() -> Vec<u8> {
    use tiff::encoder::{TiffEncoder, colortype::RGB8};
    use tiff::tags::Tag;

    let mut bytes = Cursor::new(Vec::new());
    let mut encoder = TiffEncoder::new(&mut bytes).expect("encoder");
    let mut image = encoder.new_image::<RGB8>(6, 4).expect("image");
    image
        .encoder()
        .write_tag(Tag::Unknown(700), XMP.as_bytes())
        .expect("xmp");
    image
        .write_data(picture(6, 4).to_rgb8().as_raw())
        .expect("pixels");
    bytes.into_inner()
}

#[test]
fn a_position_in_webp_or_tiff_xmp_goes_with_the_rest() {
    for (label, original) in [("webp", webp_with_xmp()), ("tiff", tiff_with_xmp())] {
        for (metadata, title) in [
            (MetadataPolicy::RemoveLocation, true),
            (MetadataPolicy::Strip(Vec::new()), false),
        ] {
            let plan = ImagePlan {
                metadata: metadata.clone(),
                ..ImagePlan::default()
            };

            let result = transform_image(&original, &plan).expect(label);

            let what = format!("{label} {metadata:?}");
            assert!(!holds(&result.bytes, "52,5.0N"), "{what}");
            assert!(!holds(&result.bytes, "4,19.0E"), "{what}");
            assert_eq!(holds(&result.bytes, "Kept title"), title, "{what}");
            assert_eq!(dimensions(&result.bytes), (6, 4), "{what}");
        }
    }
}

/// A JPEG followed by a second picture, listed by an MPF segment, and a video.
fn jpeg_with_trailers() -> Vec<u8> {
    let primary = jpeg_with_tags(6, 4);
    let mut bytes = primary[..2].to_vec();
    bytes.extend_from_slice(&[0xFF, 0xE2, 0, 10]);
    bytes.extend_from_slice(b"MPF\0MM\0*");
    bytes.extend_from_slice(&primary[2..]);
    bytes.extend_from_slice(&jpeg_with_tags(4, 4));
    bytes.extend_from_slice(b"\0\0\0\x18ftypmp42 motion video 52,5.0N");
    bytes
}

#[test]
fn what_follows_a_jpeg_goes_when_its_position_must() {
    let original = jpeg_with_trailers();
    for plan in [
        ImagePlan {
            metadata: MetadataPolicy::RemoveLocation,
            ..ImagePlan::default()
        },
        ImagePlan {
            metadata: MetadataPolicy::Strip(vec![KeptField::Copyright]),
            ..ImagePlan::default()
        },
        ImagePlan {
            turn: Some(Turn::Half),
            rotate_pixels: true,
            unaligned: UnalignedRotation::OrientationTag,
            metadata: MetadataPolicy::RemoveLocation,
            ..ImagePlan::default()
        },
    ] {
        let result = transform_image(&original, &plan).expect("transform");

        assert!(result.bytes.ends_with(&[0xFF, 0xD9]), "{plan:?}");
        assert!(!holds(&result.bytes, "ftypmp42"), "{plan:?}");
        assert!(!holds(&result.bytes, "MPF\0"), "{plan:?}");
        assert!(
            result.notes.contains(&ImageNote::ExtrasRemoved)
                || result.notes.contains(&ImageNote::FirstFrameOnly),
            "{plan:?}"
        );
        assert_eq!(dimensions(&result.bytes), (6, 4), "{plan:?}");
    }
    let kept = transform_image(
        &original,
        &ImagePlan {
            turn: Some(Turn::Half),
            ..ImagePlan::default()
        },
    )
    .expect("rotate");
    assert!(holds(&kept.bytes, "ftypmp42"));
}

/// An EXIF block whose second directory holds a thumbnail with a recognisable content.
fn exif_with_thumbnail() -> Vec<u8> {
    let entry = |tag: u16, value: u32| {
        let mut entry = tag.to_le_bytes().to_vec();
        entry.extend_from_slice(&4_u16.to_le_bytes());
        entry.extend_from_slice(&1_u32.to_le_bytes());
        entry.extend_from_slice(&value.to_le_bytes());
        entry
    };
    let mut exif = b"II*\0\x08\0\0\0".to_vec();
    // First directory at 8 (one entry, ends at 26), second at 26 (two, ends at 56).
    exif.extend_from_slice(&1_u16.to_le_bytes());
    exif.extend(entry(0x0112, 1));
    exif.extend_from_slice(&26_u32.to_le_bytes());
    exif.extend_from_slice(&2_u16.to_le_bytes());
    exif.extend(entry(0x0201, 56));
    exif.extend(entry(0x0202, 16));
    exif.extend_from_slice(&0_u32.to_le_bytes());
    exif.extend_from_slice(b"OLD-THUMBNAIL!!!");
    exif
}

#[test]
fn the_old_thumbnail_is_blanked_not_only_unlinked() {
    let scrubbed = scrubbed_exif(exif_with_thumbnail(), false).expect("scrubbed");

    assert!(!holds(&scrubbed, "THUMBNAIL"));
    assert_eq!(block_tags(&scrubbed), vec![exif::Tag::Orientation]);
}
