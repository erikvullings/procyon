import { describe, expect, it } from 'vitest';
import type { EntryId, EntrySummary, Location } from '../../models';
import { setVaultFolders } from '../directory-table/entry-icons';
import { vaultMenuTarget } from './vault-menu';
import { setUnlockedVaults } from './vault-names';

const home: Location = { providerId: 'local', uri: 'file:///tmp' };
const safe: Location = { providerId: 'local', uri: 'file:///tmp/safe' };
const cleartext: Location = { providerId: 'vault', uri: 'vault://abc/' };

const entry = (location: Location): EntrySummary => ({
  id: location.uri as EntryId,
  location,
  name: 'safe',
  kind: 'directory',
  hidden: false,
  readOnly: false,
  metadataRevision: 0,
});

describe('vaultMenuTarget', () => {
  it('offers to unlock a locked vault folder and to lock an open one', () => {
    setVaultFolders([safe.uri]);
    setUnlockedVaults([]);
    expect(vaultMenuTarget([entry(safe)], home)).toEqual({ type: 'unlock', folder: safe });

    setUnlockedVaults([{ location: cleartext, folder: safe }]);
    expect(vaultMenuTarget([entry(safe)], home)).toEqual({ type: 'lock', location: cleartext });
  });

  it('offers to lock inside a vault and nothing elsewhere', () => {
    setVaultFolders([]);
    setUnlockedVaults([]);

    expect(vaultMenuTarget([], cleartext)).toEqual({ type: 'lock', location: cleartext });
    expect(vaultMenuTarget([entry(safe)], home)).toBeUndefined();
  });
});
