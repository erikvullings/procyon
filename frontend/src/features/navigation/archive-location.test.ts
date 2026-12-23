import { describe, expect, it } from 'vitest';
import type { EntrySummary } from '../../models/entry';
import { archiveEntryLocation, archiveRootForEntry } from './archive-location';

function entry(name: string, uri = `file:///tmp/${name}`): EntrySummary {
  return {
    id: name,
    location: { providerId: 'local', uri },
    name,
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 0,
  };
}

describe('archiveRootForEntry', () => {
  it.each([
    'photos.zip',
    'backup.7z',
    'old.RAR',
    'comic.cbz',
    'comic.cbr',
    'files.tar',
    'files.tar.gz',
    'files.tbz2',
    'document.txt.gz',
    'book.epub',
  ])('maps %s to its folder-like archive root', (name) => {
    expect(archiveRootForEntry(entry(name))).toEqual({
      providerId: 'archive',
      uri: `archive:///tmp/${name}!/`,
    });
  });

  it('leaves ordinary files to the normal open action', () => {
    expect(archiveRootForEntry(entry('notes.txt'))).toBeUndefined();
    expect(
      archiveRootForEntry({
        ...entry('notes.txt'),
        location: { providerId: 'archive', uri: 'archive:///tmp/outer.zip!/notes.txt' },
      }),
    ).toBeUndefined();
  });

  it('opens an archive stored inside another archive as a nested root', () => {
    expect(
      archiveRootForEntry({
        ...entry('nested.zip'),
        location: { providerId: 'archive', uri: 'archive:///tmp/outer.zip!/docs/nested.zip' },
      }),
    ).toEqual({ providerId: 'archive', uri: 'archive:///tmp/outer.zip!/docs/nested.zip!' });
  });
});

describe('archiveRootForEntry on another provider', () => {
  const remote = (name: string): EntrySummary => ({
    ...entry(name),
    location: { providerId: 'sftp', uri: `sftp://host/my%20dir/${name}` },
  });

  it('encodes the remote URI as the first layer of a ZIP', () => {
    expect(archiveRootForEntry(remote('a b.zip'))).toEqual({
      providerId: 'archive',
      uri: 'archive://sftp%3A%2F%2Fhost%2Fmy%2520dir%2Fa%20b.zip!/',
    });
  });

  it('browses 7z, ISO and tar archives the same way', () => {
    for (const name of ['a.7z', 'a.iso', 'a.tar.gz', 'a.tgz', 'a.tar.zst']) {
      expect(archiveRootForEntry(remote(name))?.uri).toMatch(/^archive:\/\/sftp%3A.*!\/$/);
    }
  });

  it('browses RAR archives too', () => {
    expect(archiveRootForEntry(remote('a.rar'))?.providerId).toBe('archive');
  });

  it('leaves formats that need a download alone', () => {
    expect(archiveRootForEntry(remote('notes.txt.gz'))).toBeUndefined();
  });
});

describe('archiveEntryLocation', () => {
  it('appends the inner path to the archive root', () => {
    const root = archiveRootForEntry(entry('book.epub'));
    expect(root).toBeDefined();
    expect(
      archiveEntryLocation(root as NonNullable<typeof root>, 'META-INF/container.xml'),
    ).toEqual({
      providerId: 'archive',
      uri: 'archive:///tmp/book.epub!/META-INF/container.xml',
    });
  });
});
