import type { FileManagerClient } from '../../api/client/file-manager-client.ts';
import type { CsvGeoOptions, EntrySummary, GeoDocument, GeoReadOptions } from '../../models';
import {
  CSV_AUTO_MAP_MAX_BYTES,
  geoExtension,
  isCsvEntry,
  isGeoCandidate,
  isZipEntry,
  looksLikeGeoJson,
} from './geo-document';

export interface GeoLoadRequest {
  /** The user asked for this CSV on the map, so a failed detection is shown instead of hidden. */
  readonly csvRequested: boolean;
  readonly csvOptions: CsvGeoOptions | undefined;
}

/**
 * The entry read as a geographic document; undefined when it is not one and should open some other
 * way.
 */
export async function readGeoEntry(
  client: Pick<FileManagerClient, 'readGeoFile' | 'readFileRange'>,
  entry: EntrySummary,
  signal: AbortSignal,
  request: GeoLoadRequest,
): Promise<GeoDocument | undefined> {
  if (!isGeoCandidate(entry)) return undefined;
  const csv = isCsvEntry(entry);
  const extension = geoExtension(entry);
  if (csv && !request.csvRequested && (entry.size ?? 0) > CSV_AUTO_MAP_MAX_BYTES) return undefined;
  if (extension === 'json') {
    // A failed sniff only means the file opens as ordinary JSON.
    try {
      const head = await client.readFileRange(
        { location: entry.location, offset: 0, length: 4096 },
        signal,
      );
      if (!looksLikeGeoJson(new TextDecoder().decode(Uint8Array.from(head.data)))) return undefined;
    } catch {
      return undefined;
    }
  }
  const options: GeoReadOptions | undefined =
    csv && request.csvOptions !== undefined ? { csv: request.csvOptions } : undefined;
  let document: GeoDocument;
  try {
    document = await client.readGeoFile(entry.location, signal, options);
  } catch (error) {
    // Trying the map is opportunistic for CSV and zip: the table or listing is still there.
    if ((csv && !request.csvRequested) || isZipEntry(entry)) return undefined;
    throw error;
  }
  // A CSV without coordinates is just a table, unless the user asked for the map.
  if (csv && document.error != null && !request.csvRequested) return undefined;
  // `.json` and `.zip` files that hold no geographic data open as what they are.
  if (document.format === '' && document.error != null && ['json', 'zip'].includes(extension)) {
    return undefined;
  }
  return document;
}

/** The index in `next` of the feature selected in `previous`, matched by its id. */
export function sameFeature(
  previous: GeoDocument,
  index: number | undefined,
  next: GeoDocument,
): number | undefined {
  const id = index === undefined ? undefined : previous.collection.features[index]?.id;
  if (id === undefined) return undefined;
  const found = next.collection.features.findIndex((feature) => feature.id === id);
  return found < 0 ? undefined : found;
}
