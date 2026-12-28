import { describe, expect, it, vi } from 'vitest';
import type { EntrySummary, GeoDocument } from '../../models';
import { readGeoEntry } from './geo-load';

const zip = {
  name: 'a.zip',
  extension: 'zip',
  kind: 'file',
  size: 10,
  location: { providerId: 'local', uri: 'file:///x/a.zip' },
} as EntrySummary;

const request = { csvRequested: false, csvOptions: undefined };

describe('readGeoEntry with zips (task 0532)', () => {
  it('opens a zipped shapefile and leaves other zips to the archive viewer', async () => {
    const client = { readGeoFile: vi.fn(), readFileRange: vi.fn() };
    const signal = new AbortController().signal;
    const shapefile = { format: 'shp' } as GeoDocument;
    client.readGeoFile.mockResolvedValueOnce(shapefile);
    await expect(readGeoEntry(client, zip, signal, request)).resolves.toBe(shapefile);

    client.readGeoFile.mockResolvedValueOnce({ format: '', error: { message: 'none' } });
    await expect(readGeoEntry(client, zip, signal, request)).resolves.toBeUndefined();

    client.readGeoFile.mockRejectedValueOnce(new Error('locked'));
    await expect(readGeoEntry(client, zip, signal, request)).resolves.toBeUndefined();
  });
});
