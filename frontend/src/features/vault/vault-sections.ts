/** The groups of the vault's sidebar (task 0555). */

import type { VaultItemSummary, VaultItemType } from '../../models';

export type VaultSectionId = 'all' | 'logins' | 'codes' | 'wifi' | 'keys' | 'cards' | 'notes';

export interface VaultSection {
  readonly id: VaultSectionId;
  /** The item types made in this section; `all` has every one. */
  readonly kinds: readonly string[];
}

export const VAULT_SECTIONS: readonly VaultSection[] = [
  { id: 'all', kinds: [] },
  { id: 'logins', kinds: ['website', 'computer'] },
  { id: 'codes', kinds: ['totp'] },
  { id: 'wifi', kinds: ['wifi'] },
  { id: 'keys', kinds: ['apiKey', 'sshKey', 'license'] },
  { id: 'cards', kinds: ['card', 'identity'] },
  { id: 'notes', kinds: ['note'] },
];

function kindsOf(id: VaultSectionId): readonly string[] {
  return VAULT_SECTIONS.find((section) => section.id === id)?.kinds ?? [];
}

export function itemsInSection(
  id: VaultSectionId,
  items: readonly VaultItemSummary[],
): VaultItemSummary[] {
  const kinds = kindsOf(id);
  return items.filter(
    (item) => id === 'all' || kinds.includes(item.kind) || (id === 'codes' && item.hasCode),
  );
}

export function sectionTypes(id: VaultSectionId, types: readonly VaultItemType[]): VaultItemType[] {
  if (id === 'all') return [...types];
  return kindsOf(id).flatMap((kind) => types.filter((type) => type.kind === kind));
}
