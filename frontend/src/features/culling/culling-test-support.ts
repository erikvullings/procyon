import type { EntrySummary } from '../../models';

/** A file entry in `mock:///folder`, for culling tests. */
export function photoEntry(name: string, folder = 'photos'): EntrySummary {
  const uri = `mock:///${folder}/${name}`;
  return {
    id: uri,
    location: { providerId: 'mock', uri },
    name,
    kind: 'file',
    extension: name.slice(name.lastIndexOf('.') + 1),
    hidden: false,
    readOnly: false,
    metadataRevision: 0,
  };
}
