import type { EntrySummary } from '../../models/entry';
import type { Location } from '../../models/location';

export const ARCHIVE_SUFFIXES = [
  '.tar.bz2',
  '.tar.gz',
  '.tar.xz',
  '.tar.zst',
  '.tar.lz4',
  '.tar.lzma',
  '.tbz2',
  '.7z',
  '.bz2',
  '.cbr',
  '.cbz',
  '.epub',
  '.gz',
  '.rar',
  '.tar',
  '.tbz',
  '.tgz',
  '.txz',
  '.xz',
  '.zst',
  '.lz4',
  '.lzma',
  '.deb',
  '.rpm',
  '.cab',
  '.iso',
  '.cpio',
  '.dmg',
  '.zip',
] as const;

/** True when the file name has a supported archive suffix. */
export function hasArchiveSuffix(name: string): boolean {
  const lowerName = name.toLocaleLowerCase('en-US');
  return ARCHIVE_SUFFIXES.some((suffix) => lowerName.endsWith(suffix));
}

/** Archives the backend lists on another provider through ranged reads: ZIP, 7z and ISO read
 * only their directory structures, tar (plain or compressed) streams through the file once. */
const REMOTE_BROWSABLE_SUFFIXES = [
  '.zip',
  '.cbz',
  '.epub',
  '.7z',
  '.iso',
  '.tar',
  '.tar.gz',
  '.tgz',
  '.tar.bz2',
  '.tbz2',
  '.tbz',
  '.tar.xz',
  '.txz',
  '.tar.zst',
  '.tar.lz4',
] as const;

function isRemoteBrowsable(name: string): boolean {
  const lowerName = name.toLocaleLowerCase('en-US');
  return REMOTE_BROWSABLE_SUFFIXES.some((suffix) => lowerName.endsWith(suffix));
}

/** Percent-encodes everything but unreserved characters, as the backend's `remote_archive_root`. */
function encodeRemoteUri(uri: string): string {
  return Array.from(new TextEncoder().encode(uri), (byte) =>
    /[A-Za-z0-9\-._~]/.test(String.fromCharCode(byte))
      ? String.fromCharCode(byte)
      : `%${byte.toString(16).toUpperCase().padStart(2, '0')}`,
  ).join('');
}

/** Returns the folder-like archive root for a supported archive entry: a local file, or a file
 * inside another archive (`archive://outer.zip!/inner.zip` opens as `archive://outer.zip!/inner.zip!`). */
export function archiveRootForEntry(entry: EntrySummary): Location | undefined {
  if (entry.kind !== 'file' || !hasArchiveSuffix(entry.name)) return undefined;
  const { providerId, uri } = entry.location;
  if (providerId === 'local' && uri.startsWith('file://')) {
    return { providerId: 'archive', uri: `archive://${uri.slice('file://'.length)}!/` };
  }
  if (providerId !== 'archive' && providerId !== 'local' && isRemoteBrowsable(entry.name)) {
    // An archive on another provider is browsed through ranged reads, with its URI as the first layer.
    return { providerId: 'archive', uri: `archive://${encodeRemoteUri(uri)}!/` };
  }
  if (providerId === 'archive' && uri.startsWith('archive://') && !uri.endsWith('!')) {
    return { providerId: 'archive', uri: `${uri}!` };
  }
  return undefined;
}

/** Builds the location of a known entry inside an archive, given the archive's root (from
 * {@link archiveRootForEntry}) and the entry's path relative to the archive root (e.g. from an
 * OPF manifest `href` or a hardcoded path like `META-INF/container.xml`) - a direct read by a
 * path the caller already knows, without listing the archive first. */
export function archiveEntryLocation(archiveRoot: Location, innerPath: string): Location {
  return { providerId: archiveRoot.providerId, uri: `${archiveRoot.uri}${innerPath}` };
}
