import type { Location, MapSettings } from '../../models';

export const DEFAULT_TILE_TEMPLATE = 'https://maps.wikimedia.org/osm-intl/{z}/{x}/{y}.png?lang=en';
export const DEFAULT_ATTRIBUTION = '© OpenStreetMap contributors, tiles © Wikimedia';

/** The free default: OpenStreetMap data with English labels, served by Wikimedia. */
export const DEFAULT_MAP_SETTINGS: MapSettings = {
  onlineTiles: true,
  basemapKind: 'raster',
  urlTemplate: DEFAULT_TILE_TEMPLATE,
  styleUrl: '',
  pmtilesLocation: null,
  attribution: DEFAULT_ATTRIBUTION,
  maxZoom: 19,
  remoteHost: 'maps.wikimedia.org',
  geocoder: 'photon',
  geocoderUrl: '',
};

/** i18n keys of the `map` group describing why the settings cannot be saved. */
export type MapSettingsProblem =
  | 'urlInvalid'
  | 'urlPlaceholders'
  | 'attributionRequired'
  | 'zoomRange'
  | 'pmtilesFile'
  | 'geocoderUrlInvalid';

function parseUrl(text: string, withPlaceholders: boolean): URL | undefined {
  try {
    return new URL(
      withPlaceholders
        ? text.replaceAll('{z}', '0').replaceAll('{x}', '0').replaceAll('{y}', '0')
        : text,
    );
  } catch {
    return undefined;
  }
}

function acceptableUrl(url: URL | undefined): url is URL {
  if (url === undefined || url.username !== '' || url.password !== '' || url.hostname === '') {
    return false;
  }
  const local = ['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
  return url.protocol === 'https:' || (url.protocol === 'http:' && local);
}

/** The host that receives typed place searches; undefined while searching is off. */
export function geocoderHostOf(settings: MapSettings): string | undefined {
  if (!settings.onlineTiles || settings.geocoder === 'none') return undefined;
  if (settings.geocoder === 'photon') return 'photon.komoot.io';
  const url = parseUrl(settings.geocoderUrl, false);
  return acceptableUrl(url) ? url.host : undefined;
}

/** Mirrors the backend's rules so the editor can explain a problem before saving. */
export function validateMapSettings(settings: MapSettings): MapSettingsProblem | undefined {
  if (settings.geocoder === 'custom' && !acceptableUrl(parseUrl(settings.geocoderUrl, false))) {
    return 'geocoderUrlInvalid';
  }
  if (settings.basemapKind === 'raster') {
    for (const placeholder of ['{z}', '{x}', '{y}']) {
      if (!settings.urlTemplate.includes(placeholder)) return 'urlPlaceholders';
    }
    if (!acceptableUrl(parseUrl(settings.urlTemplate, true))) return 'urlInvalid';
    if (settings.attribution.trim() === '') return 'attributionRequired';
    if (!Number.isInteger(settings.maxZoom) || settings.maxZoom < 1 || settings.maxZoom > 24) {
      return 'zoomRange';
    }
    return undefined;
  }
  if (settings.basemapKind === 'style') {
    return acceptableUrl(parseUrl(settings.styleUrl, false)) ? undefined : 'urlInvalid';
  }
  if (!settings.pmtilesLocation?.uri.toLowerCase().endsWith('.pmtiles')) return 'pmtilesFile';
  return settings.attribution.trim() === '' ? 'attributionRequired' : undefined;
}

/** The remote host a basemap contacts, for the "requests go to ..." notice; undefined for files. */
export function remoteHostOf(settings: MapSettings): string | undefined {
  if (settings.basemapKind === 'pmtiles') return undefined;
  const url =
    settings.basemapKind === 'raster'
      ? parseUrl(settings.urlTemplate, true)
      : parseUrl(settings.styleUrl, false);
  return url?.host === '' ? undefined : url?.host;
}

/** Accepts a `file://` URI or an absolute path and returns the matching local location. */
export function locationFromPathInput(text: string): Location | null {
  const trimmed = text.trim();
  if (trimmed === '') return null;
  if (trimmed.startsWith('file://')) return { providerId: 'local', uri: trimmed };
  if (/^[A-Za-z]:[\\/]/.test(trimmed)) {
    return { providerId: 'local', uri: `file:///${encodeURI(trimmed.replaceAll('\\', '/'))}` };
  }
  if (trimmed.startsWith('/')) return { providerId: 'local', uri: `file://${encodeURI(trimmed)}` };
  return null;
}

/** The path shown in the text field for a stored location. */
export function pathInputFromLocation(location: Location | null | undefined): string {
  if (location == null) return '';
  try {
    return decodeURI(location.uri.replace(/^file:\/\//, ''));
  } catch {
    return location.uri;
  }
}
