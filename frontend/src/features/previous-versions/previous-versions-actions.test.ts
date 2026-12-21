import { describe, expect, it } from 'vitest';
import type { PreviousVersionsResult } from '../../models';
import { showLocation } from './previous-versions-actions';

type Version = PreviousVersionsResult['versions'][number];

const version = (isDirectory: boolean): Version => ({
  source: 'zfs',
  snapshot: 'daily',
  size: 3,
  isDirectory,
  location: { providerId: 'local', uri: 'file:///data/.zfs/snapshot/daily/docs/a.txt' },
});

describe('showLocation', () => {
  it('opens the snapshot folder that holds a file copy', () => {
    expect(showLocation(version(false)).uri).toBe('file:///data/.zfs/snapshot/daily/docs');
  });

  it('opens a folder copy itself', () => {
    expect(showLocation(version(true)).uri).toBe('file:///data/.zfs/snapshot/daily/docs/a.txt');
  });
});
