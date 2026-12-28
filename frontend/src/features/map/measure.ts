/** Geodesic measuring on the WGS84 ellipsoid for the shared map (task 0532). */
import { Geodesic } from 'geographiclib-geodesic';

/** `[longitude, latitude]` */
export type MeasurePoint = readonly [number, number];

export interface Measurement {
  /** Metres along the points; the perimeter of a closed shape. */
  readonly length: number;
  /** Square metres inside a closed shape. */
  readonly area?: number;
}

export function measure(points: readonly MeasurePoint[], closed: boolean): Measurement {
  const shape = closed && points.length > 2;
  const polygon = Geodesic.WGS84.Polygon(!shape);
  for (const [longitude, latitude] of points) polygon.AddPoint(latitude, longitude);
  const result = polygon.Compute(false, true);
  return shape
    ? { length: result.perimeter, area: Math.abs(result.area ?? 0) }
    : { length: points.length > 1 ? result.perimeter : 0 };
}

/** The measured line or shape and its corners, for drawing. */
export function measureGeoJson(
  points: readonly MeasurePoint[],
  closed: boolean,
): GeoJSON.FeatureCollection {
  const positions = points.map(([longitude, latitude]) => [longitude, latitude]);
  const feature = (geometry: GeoJSON.Geometry): GeoJSON.Feature => ({
    type: 'Feature',
    geometry,
    properties: {},
  });
  const first = positions[0];
  const path =
    first === undefined || positions.length < 2
      ? []
      : [
          feature(
            closed && positions.length > 2
              ? { type: 'Polygon', coordinates: [[...positions, first]] }
              : { type: 'LineString', coordinates: positions },
          ),
        ];
  return {
    type: 'FeatureCollection',
    features: [...path, ...positions.map((coordinates) => feature({ type: 'Point', coordinates }))],
  };
}

function amount(value: number, unit: string): string {
  const digits = value < 10 ? 2 : value < 100 ? 1 : 0;
  return `${new Intl.NumberFormat(undefined, { maximumFractionDigits: digits }).format(value)} ${unit}`;
}

export function formatDistance(metres: number): string {
  return metres < 1000 ? amount(Math.round(metres), 'm') : amount(metres / 1000, 'km');
}

export function formatArea(squareMetres: number): string {
  return squareMetres < 1_000_000
    ? amount(Math.round(squareMetres), 'm²')
    : amount(squareMetres / 1_000_000, 'km²');
}
