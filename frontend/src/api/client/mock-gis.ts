import type { GeocodeResponse, GeoDocument, GeoReadOptions, Location } from '../../models';

const LAYERS = [
  { name: 'cities', featureCount: 1 },
  { name: 'towers', featureCount: 1 },
];

/** Deterministic GIS files for the mock runtime (task 0532); undefined for other formats. */
export function mockGisDocument(
  location: Location,
  options?: GeoReadOptions,
): GeoDocument | undefined {
  const extension = location.uri.split('.').pop()?.toLowerCase();
  if (extension !== 'gpkg' && extension !== 'shp' && extension !== 'fgb') return undefined;
  const layer = options?.layer ?? 'cities';
  const [longitude, latitude, name] =
    layer === 'towers' ? [5.3872, 52.1552, 'Lange Jan'] : [5.12, 52.09, 'Utrecht'];
  return {
    format: extension,
    collection: {
      type: 'FeatureCollection',
      features: [
        {
          type: 'Feature',
          geometry: { type: 'Point', coordinates: [longitude as number, latitude as number] },
          properties: { name },
        },
      ],
    },
    totalFeatures: 1,
    displayedFeatures: 1,
    truncated: false,
    bounds: [longitude as number, latitude as number, longitude as number, latitude as number],
    warnings: [],
    skipped: [],
    ...(extension === 'gpkg' ? { layers: LAYERS, layer } : {}),
  };
}

const MOCK_PLACES = [
  { name: 'Utrecht', detail: 'Netherlands', longitude: 5.1214, latitude: 52.0907 },
  { name: 'Delft', detail: 'South Holland, Netherlands', longitude: 4.3571, latitude: 52.0116 },
];

/** Fixed places for development without a geocoder; nothing is sent anywhere. */
export function mockPlaces(query: string): GeocodeResponse {
  const wanted = query.trim().toLowerCase();
  return {
    places: MOCK_PLACES.filter((place) => place.name.toLowerCase().includes(wanted)),
    attribution: 'Mock places',
  };
}
