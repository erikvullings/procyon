import m from 'mithril';
import type { VaultClient } from '../../api/client/vault-client';
import { t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import type { VaultStatus } from '../../models';

/**
 * Shows a new recovery key and puts a copy in the person's own vault: at once when that is open,
 * after its master password when locked, or after making one when there is none.
 */
export class RecoveryKeyKeeper {
  private status: VaultStatus | undefined;
  private stored = false;
  private password = '';
  private repeated = '';
  private mismatch = false;

  constructor(
    private readonly secrets: VaultClient,
    private readonly recoveryKey: string,
    private readonly folderName: string,
  ) {}

  /** Whether a copy of the key is in the person's vault. */
  get saved(): boolean {
    return this.stored;
  }

  async start(): Promise<void> {
    this.status = await this.secrets.getVaultStatus();
    if (this.status.unlocked) await this.save();
  }

  private async save(): Promise<void> {
    await this.secrets.saveVaultItem({
      id: null,
      expectedModified: null,
      kind: 'note',
      // Dated: a folder made into a vault again gets a second key, and both are kept.
      title: `${t('encryptedFolder', 'keyTitle', { name: this.folderName })} (${formatDateTime(new Date())})`,
      tags: [],
      notes: '',
      fields: {},
      custom: [{ name: t('encryptedFolder', 'keyField'), value: this.recoveryKey, secret: true }],
    });
    this.stored = true;
    this.password = '';
    this.repeated = '';
  }

  /** Where a vault is, or would be made. */
  private vaultPath(): string | undefined {
    return this.status?.path ?? this.status?.suggestedPath ?? undefined;
  }

  /** The button that saves the key, while there is something left to do. */
  action(): { readonly label: string; readonly run: () => Promise<void> } | undefined {
    const path = this.vaultPath();
    if (this.stored || this.status === undefined || path === undefined) return undefined;
    const { exists, unlocked } = this.status;
    return {
      label: t('encryptedFolder', exists ? 'keySave' : 'keyCreateAndSave'),
      run: async () => {
        this.mismatch = !exists && this.password !== this.repeated;
        if (this.mismatch) return;
        if (!unlocked) {
          this.status = exists
            ? await this.secrets.unlockVault(path, this.password)
            : await this.secrets.createVault(path, this.password);
        }
        await this.save();
      },
    };
  }

  private passwordField(label: string, name: 'password' | 'repeated'): m.Children {
    return m('label.fm-vault-field', [
      m('span', label),
      m('input', {
        type: 'password',
        name: name === 'password' ? 'vaultPassword' : 'vaultRepeat',
        autocomplete: 'off',
        value: this[name],
        oninput: (event: Event) => {
          this[name] = (event.target as HTMLInputElement).value;
        },
      }),
    ]);
  }

  private keyVault(): m.Children {
    if (this.stored) return m('p', { role: 'status' }, t('encryptedFolder', 'keySaved'));
    if (this.action() === undefined || this.status?.unlocked === true) return undefined;
    const exists = this.status?.exists === true;
    return [
      m('p', t('encryptedFolder', 'keyOffer')),
      m('p.fm-vault-muted', this.vaultPath()),
      this.passwordField(
        t('encryptedFolder', exists ? 'keyVaultPassword' : 'keyVaultNewPassword'),
        'password',
      ),
      exists ? undefined : this.passwordField(t('encryptedFolder', 'repeatPassphrase'), 'repeated'),
      this.mismatch
        ? m('p.fm-vault-error', { role: 'alert' }, t('encryptedFolder', 'mismatch'))
        : undefined,
    ];
  }

  render(): m.Children {
    return [
      m('p', t('encryptedFolder', 'recoveryHint')),
      m('code.fm-vault-value', this.recoveryKey),
      this.keyVault(),
    ];
  }
}
