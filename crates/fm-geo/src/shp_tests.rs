use std::io::Write;

use shapefile::dbase::{FieldValue, Record, TableWriterBuilder};
use shapefile::{Point, Polygon, PolygonRing, ShapeWriter, Writer};

use super::*;

const PRJ: &str = r#"PROJCS["Amersfoort_RD_New",GEOGCS["GCS_Amersfoort",DATUM["D_Amersfoort",SPHEROID["Bessel_1841",6377397.155,299.1528128]],PRIMEM["Greenwich",0.0],UNIT["Degree",0.0174532925199433]],PROJECTION["Double_Stereographic"],PARAMETER["False_Easting",155000.0],PARAMETER["False_Northing",463000.0],PARAMETER["Central_Meridian",5.38763888888889],PARAMETER["Scale_Factor",0.9999079],PARAMETER["Latitude_Of_Origin",52.1561605555556],UNIT["Meter",1.0]]"#;

/// `.shp`, `.shx` and `.dbf` of one RD New square with a hole, named `parcel`.
fn rd_parcel() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let ring = |x: f64, y: f64, size: f64| {
        vec![
            Point::new(x, y),
            Point::new(x, y + size),
            Point::new(x + size, y + size),
            Point::new(x + size, y),
            Point::new(x, y),
        ]
    };
    let polygon = Polygon::with_rings(vec![
        PolygonRing::Outer(ring(155_000.0, 463_000.0, 1_000.0)),
        PolygonRing::Inner(ring(155_200.0, 463_200.0, 100.0)),
    ]);
    let (mut shp, mut shx, mut dbf) = (
        Cursor::new(Vec::new()),
        Cursor::new(Vec::new()),
        Cursor::new(Vec::new()),
    );
    {
        let shapes = ShapeWriter::with_shx(&mut shp, &mut shx);
        let table = TableWriterBuilder::new()
            .add_character_field("name".try_into().expect("name"), 20)
            .add_numeric_field("area".try_into().expect("name"), 12, 2)
            .build_with_dest(&mut dbf);
        let mut writer = Writer::new(shapes, table);
        let mut record = Record::default();
        record.insert(
            "name".into(),
            FieldValue::Character(Some("<i>A</i>".into())),
        );
        record.insert("area".into(), FieldValue::Numeric(Some(1.5)));
        writer
            .write_shape_and_record(&polygon, &record)
            .expect("write");
    }
    (shp.into_inner(), shx.into_inner(), dbf.into_inner())
}

fn assert_amersfoort(document: &GeoDocument) {
    assert_eq!(document.format, GeoFormat::Shapefile);
    assert!(document.warnings.is_empty(), "{:?}", document.warnings);
    let feature = &document.features[0];
    assert_eq!(feature["geometry"]["type"], "Polygon");
    assert_eq!(
        feature["geometry"]["coordinates"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(feature["properties"]["name"], "<i>A</i>");
    assert_eq!(feature["properties"]["area"], 1.5);
    let [west, south, ..] = document.bounds.expect("bounds");
    assert!((west - 5.3872).abs() < 0.001, "{west}");
    assert!((south - 52.1552).abs() < 0.001, "{south}");
}

#[test]
fn reads_an_rd_new_shapefile_with_its_prj_and_attributes() {
    let (shp, shx, dbf) = rd_parcel();
    for shx in [Some(shx.as_slice()), None] {
        let document = read_shapefile(
            ShapefileParts {
                shp: &shp,
                shx,
                dbf: Some(&dbf),
                prj: Some(PRJ.as_bytes()),
                cpg: None,
            },
            Limits::default(),
        )
        .expect("read");
        assert_amersfoort(&document);
    }
}

#[test]
fn without_sidecars_the_system_is_guessed_and_said_so() {
    let (shp, ..) = rd_parcel();
    let document = read_shapefile(
        ShapefileParts {
            shp: &shp,
            ..ShapefileParts::default()
        },
        Limits::default(),
    )
    .expect("read");
    let codes: Vec<_> = document.warnings.iter().map(|w| w.code).collect();
    assert_eq!(codes, [codes::SHP_NO_PRJ, codes::SHP_NO_DBF]);
    assert!((document.bounds.expect("bounds")[0] - 5.3872).abs() < 0.001);
}

fn zipped(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("entry");
        zip.write_all(data).expect("data");
    }
    zip.finish().expect("zip").into_inner()
}

#[test]
fn reads_shapefiles_inside_a_zip() {
    let (shp, shx, dbf) = rd_parcel();
    let bytes = zipped(&[
        ("data/Parcel.SHP", &shp),
        ("data/parcel.shx", &shx),
        ("data/parcel.dbf", &dbf),
        ("data/parcel.prj", PRJ.as_bytes()),
        ("readme.txt", b"hello"),
    ]);
    let mut archive = ShapefileZip::open(&bytes).expect("zip");
    assert_eq!(archive.layers(), ["data/Parcel"]);
    assert_amersfoort(&archive.read(0, Limits::default()).expect("layer"));
    let none = zipped(&[("a.txt", b"x")]);
    for bytes in [none.as_slice(), b"not a zip"] {
        assert_eq!(
            ShapefileZip::open(bytes).err().map(|m| m.code),
            Some(codes::SHP_ZIP_NONE)
        );
    }
}

#[test]
fn hostile_and_truncated_input_never_panics() {
    let (shp, shx, dbf) = rd_parcel();
    let read = |shp: &[u8], shx: &[u8], dbf: &[u8]| {
        let _ = read_shapefile(
            ShapefileParts {
                shp,
                shx: Some(shx),
                dbf: Some(dbf),
                ..ShapefileParts::default()
            },
            Limits::default(),
        );
    };
    for length in 0..shp.len() {
        read(&shp[..length], &shx, &dbf);
    }
    for length in 0..dbf.len() {
        read(&shp, &shx, &dbf[..length]);
    }
    // Every aligned word replaced by huge and negative numbers: counts, offsets and lengths.
    for bytes in [
        u32::MAX.to_le_bytes(),
        [0x7f, 0xff, 0xff, 0xff],
        [1, 0, 0, 0],
    ] {
        for at in (24..shp.len() - 4).step_by(2) {
            let mut damaged = shp.clone();
            damaged[at..at + 4].copy_from_slice(&bytes);
            read(&damaged, &shx, &dbf);
        }
        for at in 100..shx.len() - 4 {
            let mut damaged = shx.clone();
            damaged[at..at + 4].copy_from_slice(&bytes);
            read(&shp, &damaged, &dbf);
        }
        for at in 0..dbf.len() - 4 {
            let mut damaged = dbf.clone();
            damaged[at..at + 4].copy_from_slice(&bytes);
            read(&shp, &shx, &damaged);
        }
    }
}

#[test]
fn a_failed_guess_is_not_called_a_guess() {
    let (mut shp, ..) = rd_parcel();
    // Header extent of a UTM file, which cannot be recognised.
    for (at, value) in [
        (36, 583_960.0_f64),
        (44, 4_507_523.0),
        (52, 584_960.0),
        (60, 4_508_523.0),
    ] {
        shp[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    let document = read_shapefile(
        ShapefileParts {
            shp: &shp,
            ..ShapefileParts::default()
        },
        Limits::default(),
    )
    .expect("read");
    let codes: Vec<_> = document.warnings.iter().map(|w| w.code).collect();
    assert_eq!(codes, ["shpNoPrjUnknown", codes::SHP_NO_DBF]);
}

/// A zip of `count` copies of the parcel.
fn parcels(count: usize) -> Vec<u8> {
    let (shp, shx, dbf) = rd_parcel();
    let names: Vec<[String; 3]> = (0..count)
        .map(|n| ["shp", "shx", "dbf"].map(|extension| format!("p{n:03}.{extension}")))
        .collect();
    let entries: Vec<(&str, &[u8])> = names
        .iter()
        .flat_map(|[a, b, c]| {
            [
                (a.as_str(), shp.as_slice()),
                (b.as_str(), shx.as_slice()),
                (c.as_str(), dbf.as_slice()),
            ]
        })
        .collect();
    zipped(&entries)
}

#[test]
fn the_layers_of_a_zip_share_the_position_limit_and_the_attribute_budget() {
    let bytes = parcels(2);
    let mut archive = ShapefileZip::open(&bytes).expect("zip");
    // One parcel has ten positions.
    let limits = Limits {
        max_positions: 15,
        ..Limits::default()
    };
    let first = archive.read(0, limits).expect("first");
    assert_eq!((first.features.len(), first.truncated), (1, false));
    let second = archive.read(1, limits).expect("second");
    assert_eq!((second.features.len(), second.truncated), (0, true));

    let mut archive = ShapefileZip::open(&bytes).expect("zip");
    let before = archive.property_budget_left(Limits::default());
    archive.read(0, Limits::default()).expect("first");
    let between = archive.property_budget_left(Limits::default());
    archive.read(1, Limits::default()).expect("second");
    let after = archive.property_budget_left(Limits::default());
    assert!(
        before > between && between > after,
        "{before} {between} {after}"
    );
}

#[test]
fn layers_beyond_the_cap_mark_the_document_truncated() {
    for (count, cut) in [(MAX_ZIP_LAYERS, false), (MAX_ZIP_LAYERS + 1, true)] {
        let bytes = parcels(count);
        let mut archive = ShapefileZip::open(&bytes).expect("zip");
        assert_eq!(archive.layers().len(), MAX_ZIP_LAYERS);
        let document = archive.read(0, Limits::default()).expect("layer");
        assert_eq!(document.truncated, cut, "{count}");
    }
}
