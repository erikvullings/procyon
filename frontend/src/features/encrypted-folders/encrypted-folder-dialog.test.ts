import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockEncryptedFolderClient } from '../../api/client/mock-encrypted-folder-client';
import { EncryptedFolderDialog, type EncryptedFolderTarget } from './encrypted-folder-dialog';

const folder = { providerId: 'mock', uri: 'mock:///safe' };
const navigate = vi.fn();
const onClose = vi.fn();

const root = () => document.body.firstElementChild as HTMLElement;
const text = () => document.body.textContent ?? '';

async function settle(): Promise<void> {
  for (let turn = 0; turn < 5; turn += 1) await Promise.resolve();
  m.redraw.sync();
}

async function mount(client: MockEncryptedFolderClient, target: EncryptedFolderTarget) {
  m.mount(root(), {
    view: () =>
      m(EncryptedFolderDialog, { open: true, client, target: () => target, navigate, onClose }),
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
});

afterEach(() => {
  m.mount(root(), null);
});

describe('EncryptedFolderDialog', () => {
  it('creates a vault, shows the recovery key once, then opens it', async () => {
    const client = new MockEncryptedFolderClient();
    await mount(client, { location: folder, holdsVault: false });

    type('passphrase', 'correct horse');
    type('repeat', 'correct house');
    await press('Create vault');
    expect(text()).toContain('do not match');
    expect((await client.getEncryptedFolders()).unlocked).toEqual([]);

    type('repeat', 'correct horse');
    await press('Create vault');
    expect(text()).toContain('MOCKR-ECOVE-RYKEY');
    expect(navigate).not.toHaveBeenCalled();

    await press('I have saved it');
    expect(navigate).toHaveBeenCalledWith({ providerId: 'vault', uri: 'vault://mock-1/' });
    expect(onClose).toHaveBeenCalled();
  });

  it('unlocks an existing vault and reports a wrong passphrase', async () => {
    const client = new MockEncryptedFolderClient();
    await client.createEncryptedFolder(folder, 'correct horse', false);
    await mount(client, { location: folder, holdsVault: true });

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
    await mount(client, { location: folder, holdsVault: true });

    type('passphrase', 'correct horse');
    await press('Unlock');

    expect((await client.getEncryptedFolders()).remembered).toEqual([folder.uri]);
  });

  it('locks the vault the pane is inside and goes back to its folder', async () => {
    const client = new MockEncryptedFolderClient();
    const { location } = await client.createEncryptedFolder(folder, 'correct horse', false);
    await mount(client, { location, holdsVault: false });

    await press('Lock vault');

    expect((await client.getEncryptedFolders()).unlocked).toEqual([]);
    expect(navigate).toHaveBeenCalledWith(folder);
  });
});
