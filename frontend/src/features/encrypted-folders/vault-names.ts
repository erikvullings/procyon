/**
 * Names for `vault://` locations (task 0535). Their address is an opaque id, so what is shown comes
 * from the folder that was unlocked.
 */
import { t } from '../../i18n';
import type { EncryptedFolder, Location } from '../../models';

let vaults = new Map<string, EncryptedFolder>();

const rootOf = (uri: string): string | undefined => /^vault:\/\/[^/]+/.exec(uri)?.[0];
const trimmed = (uri: string): string => uri.replace(/\/+$/, '');

export function setUnlockedVaults(unlocked: readonly EncryptedFolder[]): void {
  vaults = new Map(
    unlocked.flatMap((vault) => {
      const root = rootOf(vault.location.uri);
      return root === undefined ? [] : [[root, vault] as const];
    }),
  );
}

export function forgetUnlockedVault(location: Location): void {
  vaults.delete(rootOf(location.uri) ?? '');
}

/** The folder on disk holding the vault that `uri` is inside. */
export function vaultFolderOf(uri: string): Location | undefined {
  return vaults.get(rootOf(uri) ?? '')?.folder;
}

/** Where the cleartext of the vault kept in `folder` is, while it is unlocked. */
export function unlockedLocationOf(folder: Location): Location | undefined {
  return [...vaults.values()].find((vault) => trimmed(vault.folder.uri) === trimmed(folder.uri))
    ?.location;
}

export function isVaultRoot(uri: string): boolean {
  return trimmed(uri) === rootOf(uri);
}

/** A listing of a vault's folder on disk: what it holds is the encrypted form. */
export function isVaultListing(
  entries: readonly { readonly name: string; readonly kind: string }[],
): boolean {
  return ['vault.cryptomator', 'masterkey.cryptomator'].every((name) =>
    entries.some((entry) => entry.kind === 'file' && entry.name === name),
  );
}

/** The vault folder's name, for any location inside a vault. */
export function vaultNameOf(uri: string): string | undefined {
  const root = rootOf(uri);
  if (root === undefined) return undefined;
  const folder = vaults.get(root)?.folder.uri;
  const name = decodeURIComponent(
    trimmed(folder ?? '')
      .split('/')
      .at(-1) ?? '',
  );
  return name === '' ? t('encryptedFolder', 'defaultName') : name;
}

/** The vault's name when `uri` is its top folder. */
export function vaultRootName(uri: string): string | undefined {
  return isVaultRoot(uri) ? vaultNameOf(uri) : undefined;
}
