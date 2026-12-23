import { describe, expect, it } from 'vitest';
import { remoteArchiveLocation } from '../features/navigation/archive-location';
import { locationForPath, sameFileLocation } from './shell-helpers';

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
