/** The context menu's Lock and Unlock items, offered on and inside a vault folder (task 0535). */
import { t } from '../../i18n';
import type { ActionDescriptor, EntrySummary, Location } from '../../models';
import type { AvailableAction } from '../commands/availability';
import { isKnownVaultFolder } from '../directory-table/entry-icons';
import { isParentEntry } from '../panes/parent-entry';
import { unlockedLocationOf } from './vault-names';

export const LOCK_VAULT_ACTION_ID = 'client.lockVault';
export const UNLOCK_VAULT_ACTION_ID = 'client.unlockVault';

export type VaultMenuTarget =
  | { readonly type: 'lock'; readonly location: Location }
  | { readonly type: 'unlock'; readonly folder: Location };

function folderTarget(folder: Location): VaultMenuTarget | undefined {
  const cleartext = unlockedLocationOf(folder);
  if (cleartext !== undefined) return { type: 'lock', location: cleartext };
  return isKnownVaultFolder(folder.uri) ? { type: 'unlock', folder } : undefined;
}

/** What a menu opened on `entries`, in a pane showing `directory`, can lock or unlock. */
export function vaultMenuTarget(
  entries: readonly EntrySummary[],
  directory: Location,
): VaultMenuTarget | undefined {
  if (directory.providerId === 'vault') return { type: 'lock', location: directory };
  const [only, ...others] = entries;
  if (only !== undefined && others.length === 0 && !isParentEntry(only.id)) {
    const chosen = only.kind === 'directory' ? folderTarget(only.location) : undefined;
    if (chosen !== undefined) return chosen;
  }
  return folderTarget(directory);
}

export function vaultMenuActions(
  entries: readonly EntrySummary[],
  directory: Location | undefined,
): readonly AvailableAction[] {
  const target = directory === undefined ? undefined : vaultMenuTarget(entries, directory);
  if (target === undefined) return [];
  const lock = target.type === 'lock';
  const action: ActionDescriptor = {
    id: lock ? LOCK_VAULT_ACTION_ID : UNLOCK_VAULT_ACTION_ID,
    title: t('encryptedFolder', lock ? 'lock' : 'unlockMenu'),
    description: t('encryptedFolder', 'description'),
    category: 'tools',
    defaultShortcuts: [],
    contextRequirements: {},
    source: { kind: 'core' },
  };
  return [{ action, available: true }];
}
