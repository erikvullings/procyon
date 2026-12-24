import type {
  VaultImportPreview,
  VaultItem,
  VaultItemDraft,
  VaultItemSummary,
  VaultPasswordOptions,
  VaultSecretTarget,
  VaultStatus,
  VaultTotpCode,
} from '../../models';

/**
 * The person's own encrypted vault (task 0555). The backend holds the unlocked vault; secrets are
 * fetched one at a time and must not be kept in the state tree.
 */
export interface VaultClient {
  getVaultStatus(signal?: AbortSignal): Promise<VaultStatus>;
  createVault(path: string, password: string): Promise<VaultStatus>;
  unlockVault(path: string, password: string): Promise<VaultStatus>;
  /** Whether a vault file is at `path`, so it can be unlocked rather than created. */
  probeVaultFile(path: string): Promise<boolean>;
  lockVault(): Promise<VaultStatus>;
  setVaultIdleMinutes(idleMinutes: number): Promise<VaultStatus>;
  /** Takes over changes another program made to the vault file. */
  reloadVault(): Promise<void>;
  searchVaultItems(query: string, signal?: AbortSignal): Promise<VaultItemSummary[]>;
  getVaultItem(id: string, signal?: AbortSignal): Promise<VaultItem>;
  saveVaultItem(draft: VaultItemDraft): Promise<VaultItem>;
  deleteVaultItem(id: string): Promise<void>;
  revealVaultSecret(id: string, target: VaultSecretTarget): Promise<string>;
  setVaultRecoveryCodeUsed(id: string, index: number, used: boolean): Promise<VaultItem>;
  getVaultTotpCode(id: string): Promise<VaultTotpCode>;
  generateVaultPassword(options: VaultPasswordOptions): Promise<string>;
  /** Puts a secret on the clipboard. */
  copyVaultSecret(value: string): Promise<void>;
  changeVaultPassword(currentPassword: string, newPassword: string): Promise<void>;
  /** Opens the vault with the password in the system's key store (desktop only). */
  unlockVaultWithKeychain(path: string): Promise<VaultStatus>;
  setVaultKeychain(enabled: boolean): Promise<VaultStatus>;
  /** What importing another program's export would add. Changes nothing. */
  previewVaultImport(path: string): Promise<VaultImportPreview>;
  /** Imports the previewed file and returns how many items were added. */
  importIntoVault(path: string, digest: string): Promise<number>;
  /** Removes `value` from the clipboard, as far as the host allows telling it is still there. */
  clearVaultSecret(value: string): Promise<void>;
}
