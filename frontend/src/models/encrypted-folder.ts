import type { Location } from './location';

/** An unlocked Cryptomator vault (task 0535). */
export interface EncryptedFolder {
  /** The `vault://` location showing the cleartext. */
  readonly location: Location;
  /** The folder holding the vault. */
  readonly folder: Location;
}

export interface EncryptedFolders {
  readonly unlocked: readonly EncryptedFolder[];
  /** Folder URIs whose keys this device remembers. */
  readonly remembered: readonly string[];
  readonly idleMinutes: number;
}

/** Proof for a new passphrase: the current one, or the recovery key of a forgotten one. */
export type EncryptedFolderProof = { readonly current: string } | { readonly recoveryKey: string };
