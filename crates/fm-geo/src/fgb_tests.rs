use std::io::Cursor;

use flatgeobuf::geozero::geojson::GeoJson;
use flatgeobuf::{ColumnType, FgbCrs, FgbWriter, FgbWriterOptions, GeometryType};

use super::*;

/// A grid of `side * side` RD New points 1 km apart from the Amersfoort tower, with attributes.
fn grid(side: u32, index: bool) -> Vec<u8> {
    let mut writer = FgbWriter::create_with_options(
        "grid",
        GeometryType::Point,
        FgbWriterOptions {
            write_index: index,
            crs: FgbCrs {
                org: Some("EPSG"),
                code: 28992,
                ..FgbCrs::default()
            },
            ..FgbWriterOptions::default()
        },
    )
    .expect("writer");
    writer.add_column("name", ColumnType::String, |_, _| {});
    writer.add_column("number", ColumnType::Long, |_, _| {});
    for row in 0..side {
        for column in 0..side {
            let feature = format!(
                r#"{{"type":"Feature","geometry":{{"type":"Point","coordinates":[{},{}]}},"properties":{{"name":"<i>{column},{row}</i>","number":{}}}}}"#,
                155_000 + column * 1_000,
                463_000 + row * 1_000,
                row * side + column,
            );
            writer.add_feature(GeoJson(&feature)).expect("feature");
        }
    }
    let mut bytes = Vec::new();
    writer.write(&mut bytes).expect("write");
    bytes
}

fn read(
    bytes: &[u8],
    bounds: Option<Bounds>,
    max_features: usize,
) -> Result<FgbDocument, GeoMessage> {
    read_fgb(
        Cursor::new(bytes),
        bytes.len() as u64,
        bounds,
        Limits {
            max_features,
            ..Limits::default()
        },
    )
}

#[test]
fn reads_features_with_attributes_and_reprojects_them() {
    for index in [true, false] {
        let found = read(&grid(3, index), None, 100).expect("read");
        assert!(!found.viewport_query);
        let document = found.document;
        assert_eq!(document.format, GeoFormat::FlatGeobuf);
        assert_eq!(document.features.len(), 9);
        let tower = document
            .features
            .iter()
            .find(|feature| feature["properties"]["number"] == 0)
            .expect("first point");
        assert_eq!(tower["properties"]["name"], "<i>0,0</i>");
        let longitude = tower["geometry"]["coordinates"][0].as_f64().expect("x");
        assert!((longitude - 5.3872).abs() < 0.001, "{longitude}");
    }
}

#[test]
fn a_large_file_is_searched_by_bounds_through_its_index() {
    let bytes = grid(40, true);
    let first = read(&bytes, None, 100).expect("read");
    assert!(first.viewport_query && first.document.truncated);
    assert_eq!(first.document.total_features, 1_600);
    assert_eq!(first.document.features.len(), 100);
    let [_, _, east, north] = first.document.bounds.expect("whole extent");
    assert!(east > 5.9 && north > 52.45, "{east} {north}");

    // A box around the grid point 30 km east and north of the tower only.
    let target = Crs::parse("EPSG:28992")
        .expect("rd")
        .to_wgs84(185_000.0, 493_000.0)
        .expect("position");
    let near = [
        target.0 - 0.002,
        target.1 - 0.002,
        target.0 + 0.002,
        target.1 + 0.002,
    ];
    let found = read(&bytes, Some(near), 100).expect("read");
    let numbers: Vec<_> = found
        .document
        .features
        .iter()
        .map(|feature| feature["properties"]["number"].as_u64())
        .collect();
    assert_eq!(numbers, [Some(30 * 40 + 30)]);
    // The id stays the same whatever bounds were read.
    let everything = read(&bytes, Some([-180.0, -85.0, 180.0, 85.0]), 10_000).expect("read");
    let same = everything
        .document
        .features
        .iter()
        .find(|feature| feature["properties"]["number"] == 30 * 40 + 30)
        .expect("same feature");
    assert_eq!(same["id"], found.document.features[0]["id"]);
    assert!(same["id"].is_u64());
}

#[test]
fn hostile_and_truncated_files_never_panic() {
    let bytes = grid(5, true);
    let bounds = Some([4.0, 51.0, 7.0, 53.0]);
    for length in 0..bytes.len() {
        let _ = read(&bytes[..length], None, 10);
        let _ = read(&bytes[..length], bounds, 10);
    }
    for fill in [
        [0xff_u8; 4],
        [0x7f, 0xff, 0xff, 0xff],
        [0, 0, 0, 0],
        [1, 0, 0, 0],
    ] {
        for at in (8..bytes.len() - 4).step_by(2) {
            let mut damaged = bytes.clone();
            damaged[at..at + 4].copy_from_slice(&fill);
            let _ = read(&damaged, None, 10);
            let _ = read(&damaged, bounds, 10);
        }
    }
    assert!(read(b"fgb\x03fgb\0\xff\xff\xff\xff", None, 10).is_err());
}

/// WGS 84 points on both sides of the antimeridian and one at Greenwich.
fn antimeridian() -> Vec<u8> {
    let mut writer = FgbWriter::create("date line", GeometryType::Point).expect("writer");
    writer.add_column("name", ColumnType::String, |_, _| {});
    for (name, longitude) in [("east", 179.5), ("west", -179.5), ("greenwich", 0.0)] {
        let feature = format!(
            r#"{{"type":"Feature","geometry":{{"type":"Point","coordinates":[{longitude},0.5]}},"properties":{{"name":"{name}"}}}}"#
        );
        writer.add_feature(GeoJson(&feature)).expect("feature");
    }
    let mut bytes = Vec::new();
    writer.write(&mut bytes).expect("write");
    bytes
}

#[test]
fn view_bounds_of_world_copies_and_across_the_antimeridian_find_their_features() {
    let bytes = antimeridian();
    let names = |west: f64, east: f64| {
        let found = read(&bytes, Some([west, 0.0, east, 1.0]), 100).expect("read");
        let mut names: Vec<String> = found
            .document
            .features
            .iter()
            .map(|feature| {
                feature["properties"]["name"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned()
            })
            .collect();
        names.sort();
        names
    };
    for (west, east) in [(179.0, 181.0), (-181.0, -179.0), (539.0, 541.0)] {
        assert_eq!(names(west, east), ["east", "west"], "{west} {east}");
    }
    assert_eq!(names(359.0, 361.0), ["greenwich"]);
    assert_eq!(names(-361.0, -359.0), ["greenwich"]);
    assert_eq!(names(-300.0, 300.0), ["east", "greenwich", "west"]);
}
