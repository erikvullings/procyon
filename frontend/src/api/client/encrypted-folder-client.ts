import type {
  EncryptedFolder,
  EncryptedFolderProof,
  EncryptedFolders,
  Location,
} from '../../models';

/**
 * Cryptomator vaults opened as locations (task 0535). Passphrases and recovery keys are passed
 * through and must not be kept in the state tree.
 */
export interface EncryptedFolderClient {
  getEncryptedFolders(): Promise<EncryptedFolders>;
  /** Without a passphrase, opens with the keys this device remembers. */
  unlockEncryptedFolder(
    folder: Location,
    passphrase: string | undefined,
    remember: boolean,
  ): Promise<EncryptedFolder>;
  /** Makes a vault and returns its recovery key, which is shown once. */
  createEncryptedFolder(
    folder: Location,
    passphrase: string,
    remember: boolean,
  ): Promise<{ readonly location: Location; readonly recoveryKey: string }>;
  changeEncryptedFolderPassphrase(
    folder: Location,
    proof: EncryptedFolderProof,
    next: string,
  ): Promise<void>;
  lockEncryptedFolder(location: Location): Promise<EncryptedFolders>;
  setEncryptedFolderIdleMinutes(idleMinutes: number): Promise<EncryptedFolders>;
}
