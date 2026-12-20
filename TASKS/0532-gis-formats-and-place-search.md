# 0532 Maps: GeoPackage, Shapefile, FlatGeobuf, and place search

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the map review.
