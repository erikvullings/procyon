//! GeoPackage files read as geographic data through the service (task 0532).

use std::path::Path;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    GeoConversionReportDto, GeoDocumentDto, PreviewGeoConversionRequestDto, ReadGeoFileRequestDto,
    RuntimeKindDto,
};
use rusqlite::Connection;

fn service(root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    )
}

async fn read(root: &tempfile::TempDir, file: &Path, layer: Option<&str>) -> GeoDocumentDto {
    service(root)
        .read_geo_file(ReadGeoFileRequestDto {
            location: Location::from_native_path(file).expect("fixture").into(),
            csv: None,
            layer: layer.map(str::to_owned),
            bounds: None,
        })
        .await
        .expect("read")
}

/// A GeoPackage point blob in the given byte order, with an XY envelope.
fn blob(srs: i32, x: f64, y: f64) -> Vec<u8> {
    let mut bytes = vec![b'G', b'P', 0, 0b0000_0011];
    bytes.extend(srs.to_le_bytes());
    for value in [x, x, y, y] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend([1, 1, 0, 0, 0]);
    bytes.extend(x.to_le_bytes());
    bytes.extend(y.to_le_bytes());
    bytes
}

/// Two feature layers, one in RD New and one in WGS 84, plus a non-spatial table.
fn geopackage(path: &Path) {
    let db = Connection::open(path).expect("fixture");
    db.execute_batch(
        "CREATE TABLE gpkg_spatial_ref_sys (srs_name TEXT, srs_id INTEGER PRIMARY KEY,
             organization TEXT, organization_coordsys_id INTEGER, definition TEXT);
         INSERT INTO gpkg_spatial_ref_sys VALUES
             ('RD New', 28992, 'EPSG', 28992, ''), ('WGS 84', 4326, 'EPSG', 4326, '');
         CREATE TABLE gpkg_contents (table_name TEXT, data_type TEXT, identifier TEXT, srs_id INTEGER);
         INSERT INTO gpkg_contents VALUES
             ('towers', 'features', 'Towers', 28992),
             ('cities \"big\"', 'features', 'Cities', 4326),
             ('notes', 'attributes', 'Notes', 0);
         CREATE TABLE gpkg_geometry_columns (table_name TEXT, column_name TEXT, srs_id INTEGER);
         INSERT INTO gpkg_geometry_columns VALUES
             ('towers', 'geom', 28992), ('cities \"big\"', 'shape', 4326);
         CREATE TABLE towers (fid INTEGER PRIMARY KEY, geom BLOB, name TEXT, height REAL);
         CREATE TABLE \"cities \"\"big\"\"\" (fid INTEGER PRIMARY KEY, shape BLOB, name TEXT);
         CREATE TABLE notes (text TEXT);",
    )
    .expect("fixture");
    db.execute(
        "INSERT INTO towers VALUES (1, ?1, '<b>Lange Jan</b>', 98.0), (2, x'00', 'broken', NULL)",
        [blob(28992, 155_000.0, 463_000.0)],
    )
    .expect("fixture");
    db.execute(
        "INSERT INTO \"cities \"\"big\"\"\" VALUES (1, ?1, 'Utrecht')",
        [blob(4326, 5.12, 52.09)],
    )
    .expect("fixture");
}

#[tokio::test]
async fn a_geopackage_lists_its_layers_and_reprojects_the_chosen_one() {
    let root = tempfile::tempdir().expect("fixture");
    let file = root.path().join("two layers.gpkg");
    geopackage(&file);

    let first = read(&root, &file, None).await;
    assert_eq!(first.format, "gpkg");
    assert!(first.error.is_none(), "{:?}", first.error);
    assert_eq!(first.layer.as_deref(), Some("cities \"big\""));
    let layers: Vec<_> = first
        .layers
        .iter()
        .map(|layer| (layer.name.as_str(), layer.feature_count))
        .collect();
    assert_eq!(layers, [("cities \"big\"", Some(1)), ("towers", Some(2))]);
    assert_eq!(
        first.collection["features"][0]["properties"]["name"],
        "Utrecht"
    );

    let towers = read(&root, &file, Some("towers")).await;
    assert_eq!(towers.displayed_features, 2);
    let feature = &towers.collection["features"][0];
    let longitude = feature["geometry"]["coordinates"][0]
        .as_f64()
        .expect("fixture");
    let latitude = feature["geometry"]["coordinates"][1]
        .as_f64()
        .expect("fixture");
    assert!((longitude - 5.3872).abs() < 0.001, "{longitude}");
    assert!((latitude - 52.1552).abs() < 0.001, "{latitude}");
    assert_eq!(feature["properties"]["name"], "<b>Lange Jan</b>");
    assert_eq!(feature["properties"]["height"], 98.0);
    assert!(towers.collection["features"][1]["geometry"].is_null());
    assert_eq!(
        towers.warnings[0].code.as_deref(),
        Some("gisGeometrySkipped")
    );

    let unknown = read(&root, &file, Some("sqlite_master")).await;
    assert_eq!(
        unknown.error.unwrap().code.as_deref(),
        Some("gisUnknownLayer")
    );
}

#[tokio::test]
async fn damaged_or_plain_databases_report_why() {
    let root = tempfile::tempdir().unwrap();
    let text = root.path().join("text.gpkg");
    std::fs::write(&text, "not a database").unwrap();
    let plain = root.path().join("plain.gpkg");
    Connection::open(&plain)
        .unwrap()
        .execute_batch("CREATE TABLE a (b)")
        .unwrap();
    for file in [text, plain] {
        let document = read(&root, &file, None).await;
        assert_eq!(document.format, "gpkg");
        assert_eq!(document.error.unwrap().code.as_deref(), Some("gisDamaged"));
    }
}

#[tokio::test]
async fn conversion_to_geojson_keeps_every_layer() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("towns.gpkg");
    geopackage(&file);
    let response = service(&root)
        .preview_geo_conversion(PreviewGeoConversionRequestDto {
            locations: vec![Location::from_native_path(&file).unwrap().into()],
            target_format: "geojson".into(),
            csv_wkt: false,
        })
        .await
        .expect("preview");
    let report = &response.reports[0];
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.output_name.as_deref(), Some("towns.geojson"));
}

const RD_PRJ: &str = r#"PROJCS["Amersfoort_RD_New",GEOGCS["GCS_Amersfoort",DATUM["D_Amersfoort",SPHEROID["Bessel_1841",6377397.155,299.1528128]],PRIMEM["Greenwich",0.0],UNIT["Degree",0.0174532925199433]],PROJECTION["Double_Stereographic"],PARAMETER["False_Easting",155000.0],PARAMETER["False_Northing",463000.0],PARAMETER["Central_Meridian",5.38763888888889],PARAMETER["Scale_Factor",0.9999079],PARAMETER["Latitude_Of_Origin",52.1561605555556],UNIT["Meter",1.0]]"#;

/// A one-point shapefile in RD New with a `name` attribute, as `(shp, dbf)`.
fn shapefile_point() -> (Vec<u8>, Vec<u8>) {
    let mut shp = vec![0_u8; 100];
    shp[..4].copy_from_slice(&9994_i32.to_be_bytes());
    shp[32] = 1;
    shp.extend(1_i32.to_be_bytes());
    shp.extend(10_i32.to_be_bytes());
    shp.extend(1_i32.to_le_bytes());
    shp.extend(155_000.0_f64.to_le_bytes());
    shp.extend(463_000.0_f64.to_le_bytes());

    let mut dbf = vec![3, 126, 1, 1, 1, 0, 0, 0];
    dbf.extend(65_u16.to_le_bytes());
    dbf.extend(11_u16.to_le_bytes());
    dbf.resize(32, 0);
    let mut field = [0_u8; 32];
    field[..4].copy_from_slice(b"name");
    field[11] = b'C';
    field[16] = 10;
    dbf.extend(field);
    dbf.push(0x0d);
    dbf.extend(b" Lange Jan ");
    (shp, dbf)
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("entry");
        zip.write_all(data).expect("data");
    }
    zip.finish().expect("zip").into_inner()
}

fn assert_tower(document: &GeoDocumentDto) {
    assert!(document.error.is_none(), "{:?}", document.error);
    assert_eq!(document.format, "shp");
    let feature = &document.collection["features"][0];
    assert_eq!(feature["properties"]["name"], "Lange Jan");
    let longitude = feature["geometry"]["coordinates"][0].as_f64();
    assert!(
        longitude.is_some_and(|v| (v - 5.3872).abs() < 0.001),
        "{longitude:?}"
    );
}

#[tokio::test]
async fn a_shapefile_is_read_with_its_sidecars_and_from_a_zip() {
    let root = tempfile::tempdir().expect("root");
    let (shp, dbf) = shapefile_point();
    let file = root.path().join("towers.shp");
    std::fs::write(&file, &shp).expect("shp");
    std::fs::write(root.path().join("towers.dbf"), &dbf).expect("dbf");
    std::fs::write(root.path().join("towers.prj"), RD_PRJ).expect("prj");
    assert_tower(&read(&root, &file, None).await);

    let zipped = root.path().join("towers.zip");
    std::fs::write(
        &zipped,
        zip_of(&[
            ("a/towers.shp", &shp),
            ("a/towers.dbf", &dbf),
            ("a/towers.prj", RD_PRJ.as_bytes()),
        ]),
    )
    .expect("zip");
    let document = read(&root, &zipped, None).await;
    assert_tower(&document);
    assert_eq!(document.layer.as_deref(), Some("a/towers"));

    let other = root.path().join("notes.zip");
    std::fs::write(&other, zip_of(&[("a.txt", b"x")])).expect("zip");
    let document = read(&root, &other, None).await;
    assert_eq!(document.format, "");
    assert_eq!(
        document.error.expect("error").code.as_deref(),
        Some("shpZipNone")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_linked_sidecar_is_not_followed() {
    let root = tempfile::tempdir().expect("root");
    let outside = tempfile::tempdir().expect("outside");
    let (shp, dbf) = shapefile_point();
    let file = root.path().join("towers.shp");
    std::fs::write(&file, &shp).expect("shp");
    std::fs::write(outside.path().join("secret"), &dbf).expect("secret");
    std::os::unix::fs::symlink(
        outside.path().join("secret"),
        root.path().join("towers.dbf"),
    )
    .expect("link");
    let document = read(&root, &file, None).await;
    assert!(
        document.collection["features"][0]["properties"]
            .get("name")
            .is_none()
    );
}

#[tokio::test]
async fn a_flatgeobuf_file_is_read_whole_or_by_bounds_and_damage_is_reported() {
    let root = tempfile::tempdir().expect("root");
    let file = root.path().join("towns.fgb");
    std::fs::write(&file, include_bytes!("fixtures/towns.fgb")).expect("fixture");
    let document = read(&root, &file, None).await;
    assert!(document.error.is_none(), "{:?}", document.error);
    assert_eq!(document.format, "fgb");
    assert_eq!(document.displayed_features, 2);
    assert!(!document.viewport_query);

    let near = service(&root)
        .read_geo_file(ReadGeoFileRequestDto {
            location: Location::from_native_path(&file).expect("location").into(),
            csv: None,
            layer: None,
            bounds: Some([5.0, 52.0, 5.2, 52.1]),
        })
        .await
        .expect("read");
    assert_eq!(near.displayed_features, 1);
    assert_eq!(
        near.collection["features"][0]["properties"]["name"],
        "Utrecht"
    );

    let damaged = root.path().join("broken.fgb");
    std::fs::write(&damaged, b"not flatgeobuf at all").expect("file");
    let document = read(&root, &damaged, None).await;
    assert_eq!(
        document.error.expect("error").code.as_deref(),
        Some("gisDamaged")
    );
}

#[tokio::test]
async fn conversion_to_geojson_reads_a_flatgeobuf_file() {
    let root = tempfile::tempdir().expect("root");
    let file = root.path().join("towns.fgb");
    std::fs::write(&file, include_bytes!("fixtures/towns.fgb")).expect("fixture");
    let response = service(&root)
        .preview_geo_conversion(PreviewGeoConversionRequestDto {
            locations: vec![Location::from_native_path(&file).expect("location").into()],
            target_format: "geojson".into(),
            csv_wkt: false,
        })
        .await
        .expect("preview");
    let report = &response.reports[0];
    assert!(report.error.is_none(), "{:?}", report.error);
    assert_eq!(report.output_name.as_deref(), Some("towns.geojson"));
}

async fn preview(root: &tempfile::TempDir, file: &Path) -> GeoConversionReportDto {
    let mut response = service(root)
        .preview_geo_conversion(PreviewGeoConversionRequestDto {
            locations: vec![Location::from_native_path(file).expect("location").into()],
            target_format: "geojson".into(),
            csv_wkt: false,
        })
        .await
        .expect("preview");
    response.reports.remove(0)
}

fn note_codes(report: &GeoConversionReportDto) -> Vec<&str> {
    report.notes.iter().map(|note| note.code.as_str()).collect()
}

#[tokio::test]
async fn conversion_is_refused_when_the_coordinate_system_is_unknown() {
    let root = tempfile::tempdir().expect("root");
    let gpkg = root.path().join("unknown.gpkg");
    geopackage(&gpkg);
    Connection::open(&gpkg)
        .expect("fixture")
        .execute_batch(
            "UPDATE gpkg_spatial_ref_sys SET organization = 'NONE', definition = 'undefined' \
             WHERE srs_id = 28992",
        )
        .expect("fixture");

    let (mut shp, dbf) = shapefile_point();
    let bad_prj = root.path().join("bad.shp");
    std::fs::write(&bad_prj, &shp).expect("shp");
    std::fs::write(root.path().join("bad.prj"), "LOCAL_CS[\"site\"]").expect("prj");

    // A UTM extent without a .prj cannot be guessed.
    for (at, value) in [
        (36, 583_960.0_f64),
        (44, 4_507_523.0),
        (52, 584_960.0),
        (60, 4_508_523.0),
    ] {
        shp[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    let no_prj = root.path().join("bare.shp");
    std::fs::write(&no_prj, &shp).expect("shp");
    std::fs::write(root.path().join("bare.dbf"), &dbf).expect("dbf");

    for file in [gpkg, bad_prj, no_prj] {
        let report = preview(&root, &file).await;
        assert_eq!(report.output_name, None, "{}", file.display());
        assert_eq!(
            report.error.map(|error| error.code).as_deref(),
            Some("gisCannotConvertSystem"),
            "{}",
            file.display()
        );
    }
}

#[tokio::test]
async fn conversion_notes_what_was_skipped_guessed_or_still_in_the_write_ahead_log() {
    let root = tempfile::tempdir().expect("root");
    let gpkg = root.path().join("towns.gpkg");
    geopackage(&gpkg);
    let report = preview(&root, &gpkg).await;
    assert!(
        note_codes(&report).contains(&"gisGeometrySkipped"),
        "{:?}",
        report.notes
    );
    assert!(!note_codes(&report).contains(&"gisWalNotShown"));

    std::fs::write(root.path().join("towns.gpkg-wal"), b"pending").expect("wal");
    let report = preview(&root, &gpkg).await;
    assert!(
        note_codes(&report).contains(&"gisWalNotShown"),
        "{:?}",
        report.notes
    );
    let document = read(&root, &gpkg, None).await;
    assert!(
        document
            .warnings
            .iter()
            .any(|warning| warning.code.as_deref() == Some("gisWalNotShown")),
        "{:?}",
        document.warnings
    );
}
