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
  /** Folder URIs seen to hold a vault. */
  readonly known: readonly string[];
  readonly idleMinutes: number;
}

/** What a folder is to the vault dialog. */
export interface EncryptedFolderInspection {
  /** The folder itself or the nearest one above it that holds a vault. */
  readonly vaultFolder?: Location | null;
  /** Nothing but hidden files, so a vault can be made right here. */
  readonly empty: boolean;
}

/** Proof for a new passphrase: the current one, or the recovery key of a forgotten one. */
export type EncryptedFolderProof = { readonly current: string } | { readonly recoveryKey: string };
