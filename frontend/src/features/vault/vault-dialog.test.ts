import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { MockVaultClient } from '../../api/client/mock-vault-client';
import { VaultDialog } from './vault-dialog';

const root = () => document.body;
const text = () => root().textContent ?? '';

async function settle(): Promise<void> {
  for (let turn = 0; turn < 5; turn += 1) {
    await vi.advanceTimersByTimeAsync(0);
    m.redraw.sync();
  }
}

function button(label: string): HTMLButtonElement {
  const found = [...root().querySelectorAll('button')].find(
    (candidate) =>
      (candidate.getAttribute('aria-label') ?? candidate.textContent?.trim()) === label,
  );
  if (found === undefined) throw new Error(`no button ${label}: ${text()}`);
  return found;
}

async function mount(client: MockVaultClient): Promise<void> {
  m.mount(root(), {
    view: () => m(VaultDialog, { open: true, client, onClose: () => undefined }),
  });
  await settle();
}

async function vaultWithLogin(): Promise<MockVaultClient> {
  const client = new MockVaultClient();
  await client.createVault('/v', 'master');
  await client.saveVaultItem({
    id: null,
    expectedModified: null,
    kind: 'website',
    title: 'Example site',
    tags: [],
    notes: '',
    fields: { username: 'ann', password: 'hunter2' },
    custom: [],
    totp: null,
    recoveryCodes: null,
  });
  return client;
}

async function selectFirstItem(): Promise<void> {
  root().querySelector<HTMLButtonElement>('.fm-vault-list button')?.click();
  await settle();
}

describe('VaultDialog', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    m.mount(root(), null);
    document.body.innerHTML = '';
    vi.useRealTimers();
  });

  it('asks for the master password while locked and shows no items', async () => {
    const client = await vaultWithLogin();
    await client.lockVault();

    await mount(client);

    expect(root().querySelector('input[type="password"]')).not.toBeNull();
    expect(text()).not.toContain('Example site');
  });

  it('shows a password only after it is asked for', async () => {
    await mount(await vaultWithLogin());
    await selectFirstItem();
    expect(text()).toContain('ann');
    expect(text()).not.toContain('hunter2');

    button('Show').click();
    await settle();

    expect(text()).toContain('hunter2');
  });

  it('drops what it showed once the backend has locked the vault', async () => {
    const client = await vaultWithLogin();
    await mount(client);
    await selectFirstItem();
    button('Show').click();
    await settle();

    await client.lockVault();
    await vi.advanceTimersByTimeAsync(5_000);
    await settle();

    expect(text()).not.toContain('hunter2');
    expect(text()).not.toContain('Example site');
  });
});

describe('VaultDialog late replies', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    m.mount(root(), null);
    document.body.innerHTML = '';
    vi.useRealTimers();
  });

  it('drops a secret that arrives after another item was chosen', async () => {
    const client = await vaultWithLogin();
    await client.saveVaultItem({
      id: null,
      expectedModified: null,
      kind: 'website',
      title: 'Zebra site',
      tags: [],
      notes: '',
      fields: { password: 'other-secret' },
      custom: [],
      totp: null,
      recoveryCodes: null,
    });
    let answer: (value: string) => void = () => undefined;
    vi.spyOn(client, 'revealVaultSecret').mockImplementation(
      () =>
        new Promise((resolve) => {
          answer = resolve;
        }),
    );
    await mount(client);
    await selectFirstItem();
    button('Show').click();

    root().querySelectorAll<HTMLButtonElement>('.fm-vault-list button')[1]?.click();
    await settle();
    answer('hunter2');
    await settle();

    expect(text()).toContain('Zebra site');
    expect(text()).not.toContain('hunter2');
  });
});

describe('VaultDialog sections', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    m.mount(root(), null);
    document.body.innerHTML = '';
    vi.useRealTimers();
  });

  const choose = async (section: string): Promise<void> => {
    root().querySelector<HTMLButtonElement>(`[data-section="${section}"]`)?.click();
    await settle();
  };
  const detail = (): string => root().querySelector('.fm-vault-main')?.textContent ?? '';

  it('closes what another section shows, and keeps it where it belongs', async () => {
    await mount(await vaultWithLogin());
    await selectFirstItem();

    await choose('logins');
    expect(detail()).toContain('Example');

    await choose('cards');
    expect(detail()).not.toContain('Example');
  });

  it('closes a new form that belongs to another section', async () => {
    await mount(await vaultWithLogin());
    await choose('wifi');
    button('Add item… Wi-Fi network').click();
    await settle();
    expect(root().querySelector('.fm-vault-form')).not.toBeNull();

    await choose('cards');

    expect(root().querySelector('.fm-vault-form')).toBeNull();
  });
});

describe('VaultDialog first use and settings', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    m.mount(root(), null);
    document.body.innerHTML = '';
    vi.useRealTimers();
  });

  const type = async (selector: string, value: string): Promise<HTMLInputElement> => {
    const field = root().querySelector<HTMLInputElement>(selector);
    if (field === null) throw new Error(`no ${selector}: ${text()}`);
    field.value = value;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await vi.advanceTimersByTimeAsync(400);
    await settle();
    return field;
  };

  it('offers to create a vault when there is none at the path', async () => {
    await mount(new MockVaultClient());

    expect(text()).toContain('There is no vault here yet');
    expect(button('Create')).toBeDefined();
  });

  it('follows the path: an existing vault is unlocked, a missing one created', async () => {
    const client = await vaultWithLogin();
    await client.lockVault();
    await mount(client);
    expect(button('Unlock')).toBeDefined();

    await type('.fm-vault-unlock input[type="text"]', '/elsewhere');
    expect(button('Create')).toBeDefined();

    await type('.fm-vault-unlock input[type="text"]', '/v');
    expect(button('Unlock')).toBeDefined();
  });

  it('keeps the minutes being typed and saves them in steps of five', async () => {
    const client = await vaultWithLogin();
    await mount(client);

    const minutes = await type('.fm-vault-idle input', '2');
    expect(minutes.value).toBe('2');
    expect([minutes.min, minutes.step]).toEqual(['5', '5']);

    await type('.fm-vault-idle input', '25');
    minutes.dispatchEvent(new Event('change', { bubbles: true }));
    await settle();

    expect((await client.getVaultStatus()).idleMinutes).toBe(25);
    expect(minutes.value).toBe('25');
  });
});

function type(selector: string, value: string): void {
  const field = root().querySelector<HTMLInputElement>(selector);
  if (field === null) throw new Error(`no field ${selector}: ${text()}`);
  field.value = value;
  field.dispatchEvent(new Event('input'));
  m.redraw.sync();
}

describe('VaultDialog password, keychain and import', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    m.mount(root(), null);
    document.body.innerHTML = '';
    vi.useRealTimers();
  });

  it('changes the master password only when the two new ones match', async () => {
    const client = await vaultWithLogin();
    const change = vi.spyOn(client, 'changeVaultPassword');
    await mount(client);

    button('Change password').click();
    await settle();
    type('[data-field="current"]', 'master');
    type('[data-field="next"]', 'better');
    type('[data-field="repeated"]', 'bettr');
    button('Change').click();
    await settle();
    expect(text()).toContain('The passwords are not the same.');
    expect(change).not.toHaveBeenCalled();

    type('[data-field="repeated"]', 'better');
    button('Change').click();
    await settle();
    expect(change).toHaveBeenCalledWith('master', 'better');
    expect(text()).toContain('Password changed.');
    expect(root().querySelector('[data-field="current"]')).toBeNull();
  });

  it('previews an export before it imports it', async () => {
    const client = await vaultWithLogin();
    await mount(client);

    button('Import').click();
    await settle();
    type('[data-field="source"]', '/tmp/passwords.csv');
    button('Preview').click();
    await settle();
    expect(text()).toContain('Imported shop');
    expect(text()).toContain('Line 4');
    expect(text()).toContain('New: 2 · Left out: 1');
    expect(text()).toContain('Website login · New');
    expect((await client.searchVaultItems('')).length).toBe(1);

    button('Import 2 items').click();
    await settle();
    expect(text()).toContain('2 items imported.');
    expect((await client.searchVaultItems('')).length).toBe(3);
  });

  it('drops the preview when another file is named', async () => {
    await mount(await vaultWithLogin());
    button('Import').click();
    await settle();
    type('[data-field="source"]', '/tmp/passwords.csv');
    button('Preview').click();
    await settle();

    type('[data-field="source"]', '/tmp/other.csv');

    expect(text()).not.toContain('Imported shop');
  });

  it('unlocks with the key store once that was turned on', async () => {
    const client = await vaultWithLogin();
    await mount(client);
    const check = root().querySelector<HTMLInputElement>('.fm-vault-keychain input');
    check?.click();
    await settle();
    button('Lock').click();
    await settle();

    button('Unlock with Touch ID').click();
    await settle();

    expect(text()).toContain('Example site');
  });
});
