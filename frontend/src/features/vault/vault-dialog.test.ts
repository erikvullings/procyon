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
