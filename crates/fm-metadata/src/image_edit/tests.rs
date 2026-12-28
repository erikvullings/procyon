use std::io::Cursor;

use super::*;
use crate::image_tags::read_image_tags;

fn encode(format: image::ImageFormat) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::DynamicImage::new_rgb8(9, 5)
        .write_to(&mut Cursor::new(&mut bytes), format)
        .expect("encode");
    bytes
}

/// A JPEG with an Exif Make tag, an existing XMP rating + GPS and an IPTC caption.
fn rich_jpeg() -> Vec<u8> {
    let base = encode(image::ImageFormat::Jpeg);
    let mut with_make = base.clone();
    let mut metadata = Metadata::new();
    metadata.set_tag(ExifTag::Make("ACME".to_owned()));
    metadata.set_tag(ExifTag::Orientation(vec![6]));
    metadata
        .write_to_vec(&mut with_make, FileExtension::JPEG)
        .expect("write exif");

    let mut iptc = Vec::new();
    for (dataset, value) in [(120_u8, "old caption"), (15, "NEWS")] {
        iptc.extend_from_slice(&[0x1C, 2, dataset]);
        iptc.extend_from_slice(&(value.len() as u16).to_be_bytes());
        iptc.extend_from_slice(value.as_bytes());
    }
    let mut photoshop = PHOTOSHOP_HEADER.to_vec();
    photoshop.extend_from_slice(b"8BIM\x04\x04\0\0");
    photoshop.extend_from_slice(&(iptc.len() as u32).to_be_bytes());
    photoshop.extend_from_slice(&iptc);
    if iptc.len() % 2 == 1 {
        photoshop.push(0);
    }
    let mut xmp = XMP_HEADER.to_vec();
    xmp.extend_from_slice(
        br#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?><x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:exif="http://ns.adobe.com/exif/1.0/" xmlns:tiff="http://ns.adobe.com/tiff/1.0/" xmp:Rating="1" exif:GPSLatitude="52,30.0N" tiff:Make="ACME"><exif:GPSLongitude>4,54.0E</exif:GPSLongitude></rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#,
    );
    let (mut segments, rest) = split_jpeg(&with_make).expect("valid jpeg");
    let after_exif = segments.iter().position(is_exif).expect("exif segment") + 1;
    segments.insert(
        after_exif,
        JpegSegment {
            marker: 0xE1,
            payload: xmp,
        },
    );
    segments.insert(
        after_exif,
        JpegSegment {
            marker: 0xED,
            payload: photoshop,
        },
    );
    join_jpeg(&segments, rest).expect("join")
}

fn value(tags: &crate::image_tags::ImageTags, namespace: &str, name: &str) -> Option<String> {
    tags.groups
        .iter()
        .find(|group| group.namespace == namespace)?
        .tags
        .iter()
        .find(|tag| tag.name == name)
        .map(|tag| tag.value.clone())
}

fn scan_data(jpeg: &[u8]) -> &[u8] {
    let (_, rest) = split_jpeg(jpeg).expect("valid jpeg");
    rest
}

#[test]
fn edits_jpeg_fields_losslessly_and_keeps_unrelated_tags() {
    let original = rich_jpeg();
    let edit = ImageEdit {
        date_taken: Change::Set(CaptureTime {
            year: 2020,
            month: 2,
            day: 29,
            hour: 23,
            minute: 59,
            second: 58,
        }),
        gps: Change::Set(GpsPosition {
            latitude: -33.8567,
            longitude: 151.2153,
        }),
        title: Change::Set("Sun & <sea>".into()),
        description: Change::Set("A caption".into()),
        copyright: Change::Set("(c) Me".into()),
        author: Change::Set("Erik".into()),
        keywords: Change::Set(vec!["alpha".into(), "beta".into()]),
        rating: Change::Set(4),
        ..ImageEdit::default()
    };
    let edited = apply_image_edit(&original, &edit).expect("edit");

    assert_eq!(
        scan_data(&edited),
        scan_data(&original),
        "pixel data untouched"
    );
    let tags = read_image_tags(&edited);
    assert_eq!(value(&tags, "EXIF", "Make").as_deref(), Some("ACME"));
    assert_eq!(
        value(&tags, "EXIF", "Orientation").as_deref(),
        Some("row 0 at right and column 0 at top")
    );
    assert!(
        value(&tags, "EXIF", "DateTimeOriginal")
            .is_some_and(|date| date.starts_with("2020-02-29 23:59:58"))
    );
    let gps = tags.gps.expect("gps");
    assert!((gps.latitude + 33.8567).abs() < 1e-4);
    assert!((gps.longitude - 151.2153).abs() < 1e-4);
    assert_eq!(
        value(&tags, "EXIF", "ImageDescription").as_deref(),
        Some("A caption")
    );
    assert_eq!(
        value(&tags, "XMP", "dc:title").as_deref(),
        Some("Sun & <sea>")
    );
    assert_eq!(
        value(&tags, "XMP", "dc:subject").as_deref(),
        Some("alpha, beta")
    );
    assert_eq!(value(&tags, "XMP", "xmp:Rating").as_deref(), Some("4"));
    assert_eq!(value(&tags, "XMP", "tiff:Make").as_deref(), Some("ACME"));
    assert_eq!(
        value(&tags, "IPTC", "Caption-Abstract").as_deref(),
        Some("A caption")
    );
    assert_eq!(value(&tags, "IPTC", "Category").as_deref(), Some("NEWS"));
    assert_eq!(value(&tags, "IPTC", "Keywords").as_deref(), Some("alpha"));
}

#[test]
fn remove_location_strips_exif_and_xmp_coordinates_only() {
    let original = apply_image_edit(
        &rich_jpeg(),
        &ImageEdit {
            gps: Change::Set(GpsPosition {
                latitude: 10.0,
                longitude: 20.0,
            }),
            ..ImageEdit::default()
        },
    )
    .expect("add gps");
    assert!(read_image_tags(&original).gps.is_some());

    let edited = apply_image_edit(
        &original,
        &ImageEdit {
            remove_location: true,
            ..ImageEdit::default()
        },
    )
    .expect("strip");
    let tags = read_image_tags(&edited);
    assert!(tags.gps.is_none());
    assert!(tags.groups.iter().all(|group| group.namespace != "GPS"));
    assert_eq!(value(&tags, "XMP", "exif:GPSLatitude"), None);
    assert_eq!(value(&tags, "XMP", "exif:GPSLongitude"), None);
    assert_eq!(value(&tags, "XMP", "tiff:Make").as_deref(), Some("ACME"));
    assert_eq!(value(&tags, "EXIF", "Make").as_deref(), Some("ACME"));
    assert_eq!(scan_data(&edited), scan_data(&original));
}

#[test]
fn clearing_a_field_removes_it_everywhere() {
    let edited = apply_image_edit(
        &rich_jpeg(),
        &ImageEdit {
            rating: Change::Clear,
            description: Change::Clear,
            ..ImageEdit::default()
        },
    )
    .expect("edit");
    let tags = read_image_tags(&edited);
    assert_eq!(value(&tags, "XMP", "xmp:Rating"), None);
    assert_eq!(value(&tags, "IPTC", "Caption-Abstract"), None);
    assert_eq!(value(&tags, "IPTC", "Category").as_deref(), Some("NEWS"));
}

#[test]
fn remove_all_strips_everything_but_keeps_the_orientation() {
    let original = rich_jpeg();
    let edited = apply_image_edit(
        &original,
        &ImageEdit {
            remove_all: true,
            ..ImageEdit::default()
        },
    )
    .expect("strip");
    let tags = read_image_tags(&edited);
    assert_eq!(value(&tags, "EXIF", "Make"), None);
    assert!(
        tags.groups
            .iter()
            .all(|group| !matches!(group.namespace.as_str(), "XMP" | "IPTC" | "GPS"))
    );
    assert_eq!(
        value(&tags, "EXIF", "Orientation").as_deref(),
        Some("row 0 at right and column 0 at top")
    );
    assert_eq!(scan_data(&edited), scan_data(&original));
}

#[test]
fn shifts_the_stored_capture_time() {
    let original = apply_image_edit(
        &encode(image::ImageFormat::Jpeg),
        &ImageEdit {
            date_taken: Change::Set(CaptureTime {
                year: 2023,
                month: 12,
                day: 31,
                hour: 23,
                minute: 30,
                second: 0,
            }),
            ..ImageEdit::default()
        },
    )
    .expect("set date");
    let edited = apply_image_edit(
        &original,
        &ImageEdit {
            shift_date_seconds: Some(3600),
            ..ImageEdit::default()
        },
    )
    .expect("shift");
    assert_eq!(
        read_photo_info(&edited).date_taken,
        Some(CaptureTime {
            year: 2024,
            month: 1,
            day: 1,
            hour: 0,
            minute: 30,
            second: 0
        })
    );
}

#[test]
fn shift_capture_time_handles_leap_days_and_negatives() {
    let time = CaptureTime {
        year: 2024,
        month: 3,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
    };
    let back = shift_capture_time(time, -1).expect("shifted");
    assert_eq!(
        (back.month, back.day, back.hour, back.second),
        (2, 29, 23, 59)
    );
}

/// A 1x1 grey TIFF with the baseline tags and resolution the metadata writer requires.
fn tiff() -> Vec<u8> {
    let data_start = 8 + 2 + 11 * 12 + 4;
    let entries: [(u16, u16, u32, u32); 11] = [
        (0x0100, 3, 1, 1),
        (0x0101, 3, 1, 1),
        (0x0102, 3, 1, 8),
        (0x0103, 3, 1, 1),
        (0x0106, 3, 1, 1),
        (0x0111, 4, 1, data_start as u32),
        (0x0116, 3, 1, 1),
        (0x0117, 4, 1, 1),
        (0x011A, 5, 1, data_start as u32 + 1),
        (0x011B, 5, 1, data_start as u32 + 9),
        (0x0128, 3, 1, 2),
    ];
    let mut t = b"II*\0".to_vec();
    t.extend_from_slice(&8_u32.to_le_bytes());
    t.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, kind, count, value) in entries {
        t.extend_from_slice(&tag.to_le_bytes());
        t.extend_from_slice(&kind.to_le_bytes());
        t.extend_from_slice(&count.to_le_bytes());
        t.extend_from_slice(&value.to_le_bytes());
    }
    t.extend_from_slice(&0_u32.to_le_bytes());
    t.push(0x7F);
    for _ in 0..2 {
        t.extend_from_slice(&72_u32.to_le_bytes());
        t.extend_from_slice(&1_u32.to_le_bytes());
    }
    t
}

#[test]
fn tiff_and_webp_support_exif_fields_only() {
    for (name, bytes) in [("TIFF", tiff()), ("WebP", encode(image::ImageFormat::WebP))] {
        let edited = apply_image_edit(
            &bytes,
            &ImageEdit {
                description: Change::Set("hello".into()),
                author: Change::Set("Erik".into()),
                ..ImageEdit::default()
            },
        )
        .unwrap_or_else(|error| panic!("{name} edit: {error}"));
        let tags = read_image_tags(&edited);
        assert_eq!(
            value(&tags, "EXIF", "ImageDescription").as_deref(),
            Some("hello"),
            "{name}"
        );
        assert_eq!(
            value(&tags, "EXIF", "Artist").as_deref(),
            Some("Erik"),
            "{name}"
        );
        assert!(
            matches!(
                apply_image_edit(
                    &bytes,
                    &ImageEdit {
                        title: Change::Set("x".into()),
                        ..ImageEdit::default()
                    }
                ),
                Err(ImageEditError::UnsupportedField("title"))
            ),
            "{name}"
        );
    }
}

#[test]
fn png_is_reported_as_unsupported() {
    assert!(matches!(
        apply_image_edit(&encode(image::ImageFormat::Png), &ImageEdit::default()),
        Err(ImageEditError::UnsupportedFormat)
    ));
}

#[test]
fn rejects_unsupported_formats_and_invalid_values() {
    assert!(matches!(
        apply_image_edit(b"plain text", &ImageEdit::default()),
        Err(ImageEditError::UnsupportedFormat)
    ));
    assert!(matches!(
        apply_image_edit(
            &rich_jpeg(),
            &ImageEdit {
                rating: Change::Set(9),
                ..ImageEdit::default()
            }
        ),
        Err(ImageEditError::InvalidValue(_))
    ));
    assert!(editable_fields(Some("HEIC")).is_empty());
}
#[test]
fn merge_jpeg_xmp_adds_missing_fields_keeps_the_packet_and_the_pixels() {
    let additions = crate::XmpAdditions {
        description: Some("A caption".to_owned()),
        persons: vec!["Anna".to_owned()],
        ..crate::XmpAdditions::default()
    };
    let source = rich_jpeg();
    let (merged, merge) = merge_jpeg_xmp(&source, &additions).expect("merge");
    assert_eq!(
        merge.added,
        [crate::XmpField::Description, crate::XmpField::Persons]
    );
    assert_eq!(scan_data(&merged), scan_data(&source));
    let annotations = crate::parse_embedded_xmp(&merged)
        .expect("xmp")
        .expect("packet");
    assert_eq!(annotations.description.as_deref(), Some("A caption"));
    assert_eq!(annotations.persons, ["Anna"]);
    // The properties the packet had before are still there.
    assert_eq!(
        annotations.rating,
        crate::parse_embedded_xmp(&source).unwrap().unwrap().rating
    );
    // Again: nothing to add, the bytes are the input.
    let (again, merge) = merge_jpeg_xmp(&merged, &additions).expect("merge again");
    assert_eq!(again, merged);
    assert!(!merge.changed());
    // A file without a packet gets one; other formats are refused.
    let plain = encode(image::ImageFormat::Jpeg);
    let (with_packet, _) = merge_jpeg_xmp(&plain, &additions).expect("new packet");
    assert_eq!(
        crate::parse_embedded_xmp(&with_packet)
            .unwrap()
            .unwrap()
            .persons,
        ["Anna"]
    );
    assert!(matches!(
        merge_jpeg_xmp(&encode(image::ImageFormat::Png), &additions),
        Err(ImageEditError::UnsupportedFormat)
    ));
}
