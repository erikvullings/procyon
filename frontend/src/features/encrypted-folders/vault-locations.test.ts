import { describe, expect, it } from 'vitest';
import type { WorkspaceProjection } from '../../models';
import { parentLocation } from '../navigation/navigation';
import { isParentEntry, withParentEntry } from '../panes/parent-entry';
import { panesShowing, tabsInside } from './locked-tabs';
import {
  isVaultListing,
  setUnlockedVaults,
  unlockedLocationOf,
  vaultNameOf,
  vaultRootName,
} from './vault-names';

const vault = { providerId: 'vault', uri: 'vault://abc/' };

describe('vault names', () => {
  it('names a vault after its folder', () => {
    setUnlockedVaults([
      { location: vault, folder: { providerId: 'local', uri: 'file:///tmp/My%20safe' } },
    ]);

    expect(vaultRootName('vault://abc/')).toBe('My safe');
    expect(vaultRootName('vault://abc/sub')).toBeUndefined();
    expect(vaultNameOf('vault://abc/sub')).toBe('My safe');
    expect(vaultNameOf('file:///tmp')).toBeUndefined();
  });
});

describe('tabsInside', () => {
  it('finds background tabs as well as shown ones', () => {
    const tab = (uri: string) => ({ location: { providerId: 'x', uri } });
    const workspace = {
      panesById: {
        left: {
          activeTabId: 'a',
          tabOrder: ['a', 'b'],
          tabsById: { a: tab('file:///tmp'), b: tab('vault://abc/sub') },
        },
        right: { activeTabId: 'c', tabOrder: ['c'], tabsById: { c: tab('vault://abc/') } },
      },
    } as unknown as WorkspaceProjection;

    expect(tabsInside(workspace, vault)).toEqual([
      { paneId: 'left', tabId: 'b', active: false },
      { paneId: 'right', tabId: 'c', active: true },
    ]);
  });
});

describe('around a vault', () => {
  const folder = { providerId: 'local', uri: 'file:///tmp/safe' };

  it('has a way up from its top folder to the folder holding it', () => {
    setUnlockedVaults([{ location: vault, folder }]);

    expect(parentLocation(vault).uri).toBe('file:///tmp');
    expect(parentLocation({ providerId: 'vault', uri: 'vault://abc/sub' }).uri).toBe(
      'vault://abc/',
    );
    expect(isParentEntry(withParentEntry('/', [], true)[0]?.id)).toBe(true);
  });

  it('knows its folder is opened as the vault', () => {
    setUnlockedVaults([{ location: vault, folder }]);
    const file = (name: string) => ({ name, kind: 'file' });

    expect(unlockedLocationOf({ ...folder, uri: `${folder.uri}/` })).toEqual(vault);
    expect(isVaultListing([file('vault.cryptomator'), file('masterkey.cryptomator')])).toBe(true);
    expect(isVaultListing([file('vault.cryptomator')])).toBe(false);
  });

  it('finds the panes showing its encrypted files, not a folder with a similar name', () => {
    const pane = (id: string, uri: string) => ({
      id,
      activeTabId: 't',
      tabsById: { t: { location: { providerId: 'local', uri } } },
    });
    const workspace = {
      panesById: {
        a: pane('a', 'file:///tmp/safe/d'),
        b: pane('b', 'file:///tmp/safe-2'),
      },
    } as unknown as WorkspaceProjection;

    expect(panesShowing(workspace, folder)).toEqual(['a']);
  });
});
