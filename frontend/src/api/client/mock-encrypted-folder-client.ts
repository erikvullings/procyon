import type {
  EncryptedFolder,
  EncryptedFolderInspection,
  EncryptedFolderProof,
  EncryptedFolders,
  Location,
} from '../../models';
import type { EncryptedFolderClient } from './encrypted-folder-client';
import { MockClientError } from './mock-shared';

interface MockVault {
  passphrase: string;
  readonly recoveryKey: string;
}

function rejection(reason: string, message: string): MockClientError {
  return new MockClientError('invalidRequest', message, { reason });
}

/** Vaults in memory: enough to drive the dialog. Nothing is encrypted. */
export class MockEncryptedFolderClient implements EncryptedFolderClient {
  private readonly vaults = new Map<string, MockVault>();
  private readonly unlocked = new Map<string, EncryptedFolder>();
  private readonly remembered = new Set<string>();
  private idleMinutes = 15;
  /** Folder URIs that count as holding files. */
  readonly occupied = new Set<string>();

  async getEncryptedFolders(): Promise<EncryptedFolders> {
    return {
      unlocked: [...this.unlocked.values()],
      remembered: [...this.remembered],
      known: [...this.vaults.keys()],
      idleMinutes: this.idleMinutes,
    };
  }

  async inspectEncryptedFolder(folder: Location): Promise<EncryptedFolderInspection> {
    const holds = [...this.vaults.keys()].find(
      (uri) => folder.uri === uri || folder.uri.startsWith(`${uri}/`),
    );
    return {
      vaultFolder: holds === undefined ? null : { providerId: folder.providerId, uri: holds },
      empty: holds === undefined && !this.occupied.has(folder.uri),
    };
  }

  private folderVault(folder: Location): MockVault {
    const vault = this.vaults.get(folder.uri);
    if (vault === undefined) {
      throw rejection('encryptedFolderUnavailable', 'this folder holds no vault');
    }
    return vault;
  }

  private wrongSecret(): MockClientError {
    return rejection('encryptedFolderWrongSecret', 'the passphrase or recovery key is wrong');
  }

  private openFolder(folder: Location): EncryptedFolder {
    const opened = {
      folder,
      location: { providerId: 'vault', uri: `vault://mock-${this.vaults.size}/` },
    };
    this.unlocked.set(folder.uri, opened);
    return opened;
  }

  async unlockEncryptedFolder(
    folder: Location,
    passphrase: string | undefined,
    remember: boolean,
  ): Promise<EncryptedFolder> {
    const vault = this.folderVault(folder);
    if (passphrase === undefined) {
      if (!this.remembered.has(folder.uri)) throw this.wrongSecret();
    } else if (passphrase !== vault.passphrase) {
      throw this.wrongSecret();
    } else if (remember) {
      this.remembered.add(folder.uri);
    } else {
      this.remembered.delete(folder.uri);
    }
    return this.openFolder(folder);
  }

  async createEncryptedFolder(
    parent: Location,
    passphrase: string,
    remember: boolean,
    name?: string,
  ) {
    const folder =
      name === undefined ? parent : { providerId: parent.providerId, uri: `${parent.uri}/${name}` };
    if (this.vaults.has(folder.uri)) {
      throw rejection('encryptedFolderUnavailable', 'this folder already holds a vault');
    }
    const recoveryKey = 'MOCKR-ECOVE-RYKEY';
    this.vaults.set(folder.uri, { passphrase, recoveryKey });
    if (remember) this.remembered.add(folder.uri);
    return { location: this.openFolder(folder).location, recoveryKey };
  }

  async changeEncryptedFolderPassphrase(
    folder: Location,
    proof: EncryptedFolderProof,
    next: string,
  ): Promise<void> {
    const vault = this.folderVault(folder);
    const proven =
      'current' in proof
        ? proof.current === vault.passphrase
        : proof.recoveryKey === vault.recoveryKey;
    if (!proven) throw this.wrongSecret();
    vault.passphrase = next;
  }

  async lockEncryptedFolder(location: Location): Promise<EncryptedFolders> {
    for (const [folder, opened] of this.unlocked) {
      if (location.uri.startsWith(opened.location.uri)) this.unlocked.delete(folder);
    }
    return this.getEncryptedFolders();
  }

  async setEncryptedFolderIdleMinutes(idleMinutes: number): Promise<EncryptedFolders> {
    this.idleMinutes = idleMinutes;
    return this.getEncryptedFolders();
  }
}
