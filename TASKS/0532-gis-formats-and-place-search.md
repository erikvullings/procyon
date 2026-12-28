# 0532 Maps: GeoPackage, Shapefile, FlatGeobuf, and place search

Status: done
Priority: low
Subsystem: frontend, backend, geo
Depends on: none

## Context
The map features are solid: GeoJSON/GPX/KML/KMZ viewers (0277, 0279, 0280), a GeoJSON editor (0278),
CSV with coordinates, conversion and minification, elevation profiles, a photo map from GPS tags,
and a backend tile proxy that respects the default tile policy (attribution, user agent, no bulk
downloads). Missing for anyone who receives GIS data:
- **GeoPackage** (`.gpkg`, the OGC standard, SQLite-based), **Shapefile** (a `.shp` with sidecars,
  often zipped) and **FlatGeobuf** (`.fgb`) do not open on the map.
- There is no **place search** (find a town or address and fly there).
- No distance/area measurement on the map.

## Acceptance Criteria
- View GeoPackage vector layers (layer picker; the SQLite reader from 0251 can be reused), Shapefile
  (`.shp` + `.dbf` + `.prj`, also inside a zip, reprojected to WGS 84 from the `.prj`) and
  FlatGeobuf (streamed, with its spatial index for large files). Attributes show in the feature
  panel; conversion to GeoJSON uses the existing convert action.
- Place search through a configurable geocoder (default: a provider whose usage policy allows
  interactive use, with attribution and rate limit; none in offline mode). Results fly the map.
- Measure distance and area (geodesic).
- Tests with fixtures for each format, including a Shapefile in a projected CRS.

## Start here
- Geo viewers: `frontend/src/features/geo/geo-view.ts`, `geo-document.ts`, `track-format.ts`.
- Backend geo: `crates/fm-geo/`.
- SQLite reader from 0251: search `sqlite` in `crates/fm-application/src/`.

## Steps
1. GeoPackage: open with the SQLite reader; list layers from `gpkg_contents` (data_type = features);
   decode GeoPackage binary geometry (header + WKB) to GeoJSON on the backend; layer picker in the
   view.
2. Shapefile: read `.shp` + `.shx` + `.dbf` (+ `.prj`) with the `shapefile` crate, also from inside a
   zip; reproject to WGS 84 with `proj4rs` using the `.prj` WKT.
3. FlatGeobuf: `flatgeobuf` crate; use its spatial index to fetch features in the current map bounds.
4. Place search: setting `map.geocoder` = none | Photon (`https://photon.komoot.io/api?q=`) | custom
   URL; debounce 400 ms; at most 1 request per second; attribution shown; disabled offline.
5. Measure tool: click points for distance (geodesic, `geographiclib-rs` or haversine on the WGS 84
   ellipsoid) and close the shape for area.

## Verify
- Fixtures: a GeoPackage with two layers, a Shapefile in EPSG:28992 (RD New), a FlatGeobuf file.
- `cargo nextest run -p fm-geo`; `pnpm --dir frontend exec vitest run src/features/geo
  src/features/map`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the map review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: all five steps implemented.
  - Parsers: own bounded WKB/GeoPackage, DBF, shapefile-record and FlatGeobuf index/feature readers in
    `fm-geo`; the `shapefile` and `flatgeobuf` crates supply shape decoding and message schemas only.
  - `flatgeobuf` is held at 6.0: 6.1 and later need a newer `byteorder`, which is in the semantic
    worker's dependency closure. None of the new crates is in that closure.
  - Place search: backend proxy (`POST /api/v1/map/geocode`, `geocode_places`), default Photon,
    off with online map access; a custom URL must answer in Photon's format.
  - Measure: `geographiclib-geodesic` (WGS 84). Hidden on maps with editing tools.
  - Limits: zipped shapefiles open from local disk only; FlatGeobuf from a remote provider is read
    into memory (64 MiB) without streaming; converting a file too large to read whole is refused.
  - Not verified: the packaged desktop app, Windows and Linux, a live Photon request, and files
    written by GDAL/QGIS (fixtures are built by the tests).
