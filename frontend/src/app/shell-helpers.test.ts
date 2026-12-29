import { describe, expect, it } from 'vitest';
import { remoteArchiveLocation } from '../features/navigation/archive-location';
import {
  hasDiskUsageNode,
  locationForPath,
  sameFileLocation,
  splitDiskUsageRemovals,
} from './shell-helpers';

describe('sameFileLocation', () => {
  it('matches the same provider and file, whatever the URI encoding', () => {
    const left = { providerId: 'local', uri: 'file:///tmp/My%20Note.md' } as const;
    expect(sameFileLocation(left, { providerId: 'local', uri: 'file:///tmp/My Note.md' })).toBe(
      true,
    );
  });

  it('tells other files and other providers apart', () => {
    const left = { providerId: 'local', uri: 'file:///tmp/a.md' } as const;
    expect(sameFileLocation(left, { providerId: 'local', uri: 'file:///tmp/b.md' })).toBe(false);
    expect(sameFileLocation(left, { providerId: 'sftp', uri: 'file:///tmp/a.md' })).toBe(false);
  });
});

describe('server addresses and remote archives', () => {
  const local = { providerId: 'local', uri: 'file:///home/erik' };

  it('takes a typed server address to its provider', () => {
    expect(locationForPath(local, 'webdav://c1/my docs')).toEqual({
      providerId: 'webdav',
      uri: 'webdav://c1/my%20docs',
    });
    expect(locationForPath(local, 'ftps://c1/a').providerId).toBe('ftp');
  });

  it('keeps breadcrumbs of a remote archive on its server', () => {
    const current = remoteArchiveLocation('sftp://c1/data/logs.tar.gz', '/a/b');
    expect(locationForPath(current, '/data')).toEqual({
      providerId: 'sftp',
      uri: 'sftp://c1/data',
    });
    expect(locationForPath(current, '/data/logs.tar.gz!/a')).toEqual(
      remoteArchiveLocation('sftp://c1/data/logs.tar.gz', '/a'),
    );
  });
});

describe('splitDiskUsageRemovals', () => {
  const folder = 'file:///home/.cache/a';

  it('treats sources no failed entry lies in as removed', () => {
    const split = splitDiskUsageRemovals(new Set([folder, 'file:///home/.cache/b']), [
      'file:///home/.cache/b/locked.db',
    ]);
    expect([...split.removed]).toEqual([folder]);
    expect(split.partial).toEqual(['file:///home/.cache/b']);
  });

  it('keeps a source a failed entry lies in, and not a sibling that shares its name prefix', () => {
    const split = splitDiskUsageRemovals(new Set([folder]), ['file:///home/.cache/a-other/file']);
    expect([...split.removed]).toEqual([folder]);
    expect(split.partial).toEqual([]);
  });

  it('treats a failed source itself as partly removed', () => {
    const split = splitDiskUsageRemovals(new Set([folder]), [folder]);
    expect(split.removed.size).toBe(0);
    expect(split.partial).toEqual([folder]);
  });
});

describe('hasDiskUsageNode', () => {
  it('finds a node anywhere in the tree', () => {
    const leaf = {
      name: 'x',
      location: { providerId: 'local', uri: 'file:///home/x' },
      kind: 'directory' as const,
      logicalBytes: 1,
      physicalBytes: 1,
      collapsed: false,
      children: [],
    };
    const root = {
      ...leaf,
      location: { providerId: 'local', uri: 'file:///home' },
      children: [leaf],
    };
    expect(hasDiskUsageNode(root, 'file:///home/x')).toBe(true);
    expect(hasDiskUsageNode(root, 'file:///home/y')).toBe(false);
  });
});
