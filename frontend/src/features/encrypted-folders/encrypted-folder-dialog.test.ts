import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockEncryptedFolderClient } from '../../api/client/mock-encrypted-folder-client';
import { MockVaultClient } from '../../api/client/mock-vault-client';
import { setVaultFolders } from '../directory-table/entry-icons';
import { EncryptedFolderDialog, type EncryptedFolderTarget } from './encrypted-folder-dialog';

const folder = { providerId: 'mock', uri: 'mock:///safe' };
const navigate = vi.fn();
const onClose = vi.fn();

const root = () => document.body.firstElementChild as HTMLElement;
const text = () => document.body.textContent ?? '';

async function settle(): Promise<void> {
  for (let turn = 0; turn < 30; turn += 1) await Promise.resolve();
  m.redraw.sync();
}

async function mount(
  client: MockEncryptedFolderClient,
  target: EncryptedFolderTarget,
  secrets = new MockVaultClient(),
) {
  m.mount(root(), {
    view: () =>
      m(EncryptedFolderDialog, {
        open: true,
        client,
        secrets,
        target: () => target,
        navigate,
        onClose,
      }),
  });
  await settle();
}

function type(name: string, value: string): void {
  const field = document.querySelector<HTMLInputElement>(`input[name="${name}"]`);
  if (field === null) throw new Error(`no field ${name}: ${text()}`);
  field.value = value;
  field.dispatchEvent(new Event('input'));
}

async function press(label: string): Promise<void> {
  const button = [...document.querySelectorAll('button')].find(
    (found) => found.textContent?.trim() === label,
  );
  if (button === undefined) throw new Error(`no button ${label}: ${text()}`);
  button.click();
  await settle();
}

beforeEach(() => {
  document.body.replaceChildren(document.createElement('div'));
  navigate.mockReset();
  onClose.mockReset();
  setVaultFolders([]);
});

afterEach(() => {
  m.mount(root(), null);
});

describe('EncryptedFolderDialog', () => {
  it('creates a vault, shows the recovery key once, then opens it', async () => {
    const client = new MockEncryptedFolderClient();
    await mount(client, { location: folder });

    type('passphrase', 'correct horse');
    type('repeat', 'correct house');
    await press('Create vault');
    expect(text()).toContain('do not match');
    expect((await client.getEncryptedFolders()).unlocked).toEqual([]);

    type('repeat', 'correct horse');
    await press('Create vault');
    expect(text()).toContain('MOCKR-ECOVE-RYKEY');
    // Behind the key, the pane already shows the vault.
    expect(onClose).not.toHaveBeenCalled();

    await press('I have saved it');
    expect(navigate).toHaveBeenCalledWith({ providerId: 'vault', uri: 'vault://mock-1/' });
    expect(onClose).toHaveBeenCalled();
  });

  it('unlocks an existing vault and reports a wrong passphrase', async () => {
    const client = new MockEncryptedFolderClient();
    await client.createEncryptedFolder(folder, 'correct horse', false);
    await client.lockEncryptedFolder({ providerId: 'vault', uri: 'vault://mock-1/' });
    await mount(client, { location: folder });

    type('passphrase', 'battery staple');
    await press('Unlock');
    expect(document.querySelector('[role="alert"]')).not.toBeNull();
    expect(navigate).not.toHaveBeenCalled();

    type('passphrase', 'correct horse');
    await press('Unlock');
    expect(navigate).toHaveBeenCalledWith({ providerId: 'vault', uri: 'vault://mock-1/' });
  });

  it('keeps remembered keys when unlocking with the passphrase', async () => {
    const client = new MockEncryptedFolderClient();
    await client.createEncryptedFolder(folder, 'correct horse', true);
    await client.lockEncryptedFolder({ providerId: 'vault', uri: 'vault://mock-1/' });
    await mount(client, { location: folder });

    type('passphrase', 'correct horse');
    await press('Unlock');

    expect((await client.getEncryptedFolders()).remembered).toEqual([folder.uri]);
  });

  it('unlocks with the keystore on Enter when the passphrase field is left empty', async () => {
    const client = new MockEncryptedFolderClient();
    await client.createEncryptedFolder(folder, 'correct horse', true);
    await client.lockEncryptedFolder({ providerId: 'vault', uri: 'vault://mock-1/' });
    await mount(client, { location: folder });

    await press('Unlock');

    expect((await client.getEncryptedFolders()).unlocked).toHaveLength(1);
  });

  it('locks the vault the pane is inside and goes to the folder holding it', async () => {
    const client = new MockEncryptedFolderClient();
    const { location } = await client.createEncryptedFolder(folder, 'correct horse', false);
    await mount(client, { location });

    await press('Lock vault');

    expect((await client.getEncryptedFolders()).unlocked).toEqual([]);
    expect(navigate).toHaveBeenCalledWith({ providerId: folder.providerId, uri: 'mock:///' });
  });

  const fill = async () => {
    type('passphrase', 'correct horse');
    type('repeat', 'correct horse');
    await press('Create vault');
  };

  it('says how long a passphrase has to be', async () => {
    await mount(new MockEncryptedFolderClient(), { location: folder });

    type('passphrase', 'temp');
    await press('Create vault');

    expect(text()).toContain('Use at least 8 characters.');
  });

  it('makes a new folder for the vault when the folder has files', async () => {
    const client = new MockEncryptedFolderClient();
    client.occupied.add(folder.uri);
    await mount(client, { location: folder });

    await fill();

    expect((await client.getEncryptedFolders()).known).toEqual([`${folder.uri}/Vault`]);
  });

  it('offers to unlock the vault a folder lies in, not to make another', async () => {
    const client = new MockEncryptedFolderClient();
    await client.createEncryptedFolder(folder, 'correct horse', false);
    await client.lockEncryptedFolder({ providerId: 'vault', uri: 'vault://mock-1/' });
    await mount(client, { location: { providerId: 'mock', uri: `${folder.uri}/d` } });

    expect(text()).not.toContain('Create vault');
    type('passphrase', 'correct horse');
    await press('Unlock');
    expect(navigate).toHaveBeenCalled();
  });

  it('offers to open or lock a vault under the cursor that is already unlocked', async () => {
    const client = new MockEncryptedFolderClient();
    await client.createEncryptedFolder(folder, 'correct horse', false);
    await mount(client, {
      location: { providerId: 'mock', uri: 'mock:///' },
      cursorFolder: folder,
    });

    expect(document.querySelector('input[name="passphrase"]')).toBeNull();
    await press('Open');
    expect(navigate).toHaveBeenCalledWith({ providerId: 'vault', uri: 'vault://mock-1/' });
  });

  it('saves the recovery key at once in an open vault', async () => {
    const secrets = new MockVaultClient();
    await secrets.createVault('/keys.age', 'master password');
    await mount(new MockEncryptedFolderClient(), { location: folder }, secrets);

    await fill();

    const [item] = await secrets.searchVaultItems('Recovery key');
    expect(item?.title).toMatch(/^Recovery key of mock:\/\/\/safe \(.+\)$/);
  });

  it('makes a vault for the recovery key when there is none', async () => {
    const secrets = new MockVaultClient();
    await mount(new MockEncryptedFolderClient(), { location: folder }, secrets);
    await fill();

    type('vaultPassword', 'master password');
    type('vaultRepeat', 'master password');
    await press('Create vault and save');

    expect(await secrets.searchVaultItems('Recovery key')).toHaveLength(1);
    expect(onClose).toHaveBeenCalled();
  });

  it('creates in an empty folder under the cursor instead of naming a new one', async () => {
    const client = new MockEncryptedFolderClient();
    client.occupied.add('mock:///');
    await mount(client, {
      location: { providerId: 'mock', uri: 'mock:///' },
      cursorFolder: folder,
    });

    expect(document.querySelector('input[name="name"]')).toBeNull();
    await fill();

    expect((await client.getEncryptedFolders()).known).toEqual([folder.uri]);
  });
});
