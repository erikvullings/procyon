import type {
  VaultField,
  VaultImportPreview,
  VaultItem,
  VaultItemDraft,
  VaultItemSummary,
  VaultItemType,
  VaultPasswordOptions,
  VaultSecretTarget,
  VaultStatus,
  VaultTotpCode,
} from '../../models';
import type { VaultClient } from './vault-client';
import { clearWebClipboard, copyWebClipboard } from './web-clipboard-secret';

const MOCK_PATH = '/mock/Documents/procyon-vault.toml.age';

const MOCK_IMPORT = ['Imported shop', 'Imported forum'];

const field = (name: string, secret = false, multiline = false) => ({ name, secret, multiline });

const ITEM_TYPES: VaultItemType[] = [
  {
    kind: 'computer',
    fields: [field('host'), field('username'), field('password', true), field('protocol')],
  },
  {
    kind: 'website',
    fields: [field('urls', false, true), field('username'), field('password', true)],
  },
  { kind: 'totp', fields: [] },
  { kind: 'note', fields: [] },
  { kind: 'wifi', fields: [field('ssid'), field('password', true)] },
  { kind: 'apiKey', fields: [field('service'), field('key', true), field('expires')] },
  { kind: 'sshKey', fields: [field('privateKey', true, true), field('passphrase', true)] },
  { kind: 'license', fields: [field('software'), field('key', true)] },
  {
    kind: 'card',
    fields: [
      field('holder'),
      field('number', true),
      field('expires'),
      field('cvc', true),
      field('pin', true),
    ],
  },
  { kind: 'identity', fields: [field('document'), field('number', true), field('expires')] },
];

interface MockItem {
  id: string;
  kind: string;
  title: string;
  tags: string[];
  notes: string;
  fields: Record<string, string>;
  custom: { name: string; value: string; secret: boolean }[];
  totp: string | undefined;
  codes: { code: string; used: boolean }[];
}

/** Rejects like the backend does, so the UI localises mock failures too. */
function rejection(reason: string, message: string): Error {
  return Object.assign(new Error(message), { code: 'invalidRequest', details: { reason } });
}

/** An in-memory vault for `pnpm dev:mock`. Nothing is encrypted or stored. */
export class MockVaultClient implements VaultClient {
  private password: string | undefined;
  private unlocked = false;
  private idleMinutes = 5;
  private items: MockItem[] = [];
  private path = MOCK_PATH;
  private storedPassword: string | undefined;

  probeVaultFile(path: string): Promise<boolean> {
    return this.run(() => this.password !== undefined && path === this.path);
  }

  private status(): VaultStatus {
    const exists = this.password !== undefined;
    return {
      path: exists ? this.path : null,
      suggestedPath: MOCK_PATH,
      exists,
      unlocked: this.unlocked,
      idleMinutes: this.idleMinutes,
      itemTypes: ITEM_TYPES,
      keychainAvailable: true,
      keychainEnabled: this.storedPassword !== undefined,
    };
  }

  private open(): MockItem[] {
    if (!this.unlocked) throw rejection('vaultLocked', 'the vault is locked');
    return this.items;
  }

  private find(id: string): MockItem {
    const item = this.open().find((candidate) => candidate.id === id);
    if (item === undefined) throw new Error('resource not found');
    return item;
  }

  private detail(item: MockItem): VaultItem {
    const shown = (name: string, secret: boolean, multiline: boolean, value = ''): VaultField => ({
      name,
      secret,
      multiline,
      value: secret ? null : value,
      isSet: value !== '',
    });
    const specs = ITEM_TYPES.find((type) => type.kind === item.kind)?.fields ?? [];
    return {
      id: item.id,
      kind: item.kind,
      title: item.title,
      tags: item.tags,
      notes: item.notes,
      created: '2026-01-01T00:00:00Z',
      modified: '2026-01-01T00:00:00Z',
      fields: specs.map((spec) =>
        shown(spec.name, spec.secret, spec.multiline, item.fields[spec.name]),
      ),
      custom: item.custom.map((entry) => shown(entry.name, entry.secret, false, entry.value)),
      totp: item.totp === undefined ? null : { issuer: item.title, account: '' },
      recoveryCodesUsed: item.codes.map((code) => code.used),
    };
  }

  /** Runs `work`, turning a thrown rejection into a rejected promise. */
  private async run<T>(work: () => T): Promise<T> {
    return work();
  }

  getVaultStatus(): Promise<VaultStatus> {
    return this.run(() => this.status());
  }

  createVault(path: string, password: string): Promise<VaultStatus> {
    return this.run(() => {
      if (this.password !== undefined) throw rejection('vaultExists', 'a file already exists');
      if (password === '') throw rejection('vaultEmptyPassword', 'a password is needed');
      this.path = path;
      this.password = password;
      this.unlocked = true;
      return this.status();
    });
  }

  unlockVault(_path: string, password: string): Promise<VaultStatus> {
    return this.run(() => {
      if (password !== this.password) {
        throw rejection('vaultWrongPassword', 'the master password is wrong');
      }
      this.unlocked = true;
      return this.status();
    });
  }

  changeVaultPassword(currentPassword: string, newPassword: string): Promise<void> {
    return this.run(() => {
      this.open();
      if (currentPassword !== this.password) {
        throw rejection('vaultWrongPassword', 'the master password is wrong');
      }
      if (newPassword === '') throw rejection('vaultEmptyPassword', 'a password is needed');
      this.password = newPassword;
      if (this.storedPassword !== undefined) this.storedPassword = newPassword;
    });
  }

  unlockVaultWithKeychain(path: string): Promise<VaultStatus> {
    return this.run(() => {
      if (path !== this.path || this.storedPassword !== this.password) {
        throw rejection('vaultKeychainStale', 'no stored password');
      }
      this.unlocked = true;
      return this.status();
    });
  }

  setVaultKeychain(enabled: boolean): Promise<VaultStatus> {
    return this.run(() => {
      this.open();
      this.storedPassword = enabled ? this.password : undefined;
      return this.status();
    });
  }

  /** Any path ending in `.csv` holds the same two made-up logins. */
  previewVaultImport(path: string): Promise<VaultImportPreview> {
    return this.run(() => {
      const titles = new Set(this.open().map((item) => item.title));
      if (!path.endsWith('.csv')) {
        throw rejection('vaultImportUnknown', 'not an export that can be imported');
      }
      return {
        format: 'csv',
        entries: MOCK_IMPORT.map((title) => ({
          title,
          kind: 'website',
          status: titles.has(title) ? 'duplicate' : 'new',
        })),
        rejected: [{ row: 4, reason: 'noSecret' }],
        digest: path,
      };
    });
  }

  async importIntoVault(path: string, _digest: string): Promise<number> {
    const preview = await this.previewVaultImport(path);
    const added = preview.entries.filter((entry) => entry.status === 'new');
    for (const entry of added) {
      await this.saveVaultItem({
        id: null,
        expectedModified: null,
        kind: entry.kind,
        title: entry.title,
        tags: [],
        notes: '',
        fields: { username: 'ann', password: 'imported' },
        custom: [],
        totp: null,
        recoveryCodes: null,
      });
    }
    return added.length;
  }

  lockVault(): Promise<VaultStatus> {
    return this.run(() => {
      this.unlocked = false;
      return this.status();
    });
  }

  setVaultIdleMinutes(idleMinutes: number): Promise<VaultStatus> {
    return this.run(() => {
      this.idleMinutes = Math.min(240, Math.max(1, idleMinutes));
      return this.status();
    });
  }

  reloadVault(): Promise<void> {
    return this.run(() => {
      this.open();
    });
  }

  searchVaultItems(query: string): Promise<VaultItemSummary[]> {
    return this.run(() => {
      const wanted = query.trim().toLowerCase();
      return this.open()
        .filter((item) =>
          [item.title, item.kind, item.notes, ...item.tags, item.fields.username ?? ''].some(
            (text) => text.toLowerCase().includes(wanted),
          ),
        )
        .sort((a, b) => a.title.localeCompare(b.title))
        .map((item) => ({
          id: item.id,
          kind: item.kind,
          title: item.title,
          subtitle: item.fields.username ?? item.fields.host ?? '',
          hasCode: item.totp !== undefined || item.codes.length > 0,
          tags: item.tags,
        }));
    });
  }

  getVaultItem(id: string): Promise<VaultItem> {
    return this.run(() => this.detail(this.find(id)));
  }

  saveVaultItem(draft: VaultItemDraft): Promise<VaultItem> {
    return this.run(() => {
      const items = this.open();
      if (new Set(draft.custom.map((entry) => entry.name)).size !== draft.custom.length) {
        throw rejection('vaultDuplicateField', 'custom field names must be different');
      }
      if (draft.title.trim() === '') throw rejection('vaultInvalidItem', 'a title is needed');
      const current = draft.id == null ? undefined : this.find(draft.id);
      const fields = { ...current?.fields };
      for (const [name, value] of Object.entries(draft.fields)) {
        if (value === '') delete fields[name];
        else fields[name] = value;
      }
      const item: MockItem = {
        id: current?.id ?? crypto.randomUUID(),
        kind: draft.kind,
        title: draft.title.trim(),
        tags: draft.tags,
        notes: draft.notes,
        fields,
        custom: draft.custom.map((entry) => ({
          name: entry.name,
          secret: entry.secret,
          value: entry.value ?? current?.custom.find((c) => c.name === entry.name)?.value ?? '',
        })),
        totp: draft.totp == null ? current?.totp : draft.totp || undefined,
        codes:
          draft.recoveryCodes?.map((code) => ({
            code,
            used: current?.codes.some((c) => c.code === code && c.used) ?? false,
          })) ??
          current?.codes ??
          [],
      };
      this.items = [...items.filter((candidate) => candidate.id !== item.id), item];
      return this.detail(item);
    });
  }

  deleteVaultItem(id: string): Promise<void> {
    return this.run(() => {
      this.find(id);
      this.items = this.items.filter((item) => item.id !== id);
    });
  }

  revealVaultSecret(id: string, target: VaultSecretTarget): Promise<string> {
    return this.run(() => {
      const item = this.find(id);
      const value = {
        field: () => (target.type === 'field' ? item.fields[target.name] : undefined),
        custom: () =>
          target.type === 'custom'
            ? item.custom.find((entry) => entry.name === target.name)?.value
            : undefined,
        totpSecret: () => item.totp,
        recoveryCode: () =>
          target.type === 'recoveryCode' ? item.codes[target.index]?.code : undefined,
      }[target.type]();
      if (value === undefined) throw new Error('resource not found');
      return value;
    });
  }

  setVaultRecoveryCodeUsed(id: string, index: number, used: boolean): Promise<VaultItem> {
    return this.run(() => {
      const item = this.find(id);
      item.codes = item.codes.map((code, at) => (at === index ? { ...code, used } : code));
      return this.detail(item);
    });
  }

  getVaultTotpCode(id: string): Promise<VaultTotpCode> {
    return this.run(() => {
      this.find(id);
      const seconds = Math.floor(Date.now() / 1000);
      return { code: '123456', remainingSeconds: 30 - (seconds % 30), periodSeconds: 30 };
    });
  }

  generateVaultPassword(options: VaultPasswordOptions): Promise<string> {
    return this.run(() => 'x'.repeat(options.length));
  }

  copyVaultSecret(value: string): Promise<void> {
    return copyWebClipboard(value);
  }

  clearVaultSecret(value: string): Promise<void> {
    return clearWebClipboard(value);
  }
}
