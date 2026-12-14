import type { EntrySummary, SemanticJsonlKey, SemanticJsonlMapping } from '../../models';

/** Opens "Add to semantic index…" for the selected `.jsonl` file (task 0455). */
export const JSONL_INDEX_ACTION_ID = 'client.indexJsonlFile';

/** What a key of a JSONL record is used for when the file is indexed. */
export type JsonlRole =
  | 'none'
  | 'title'
  | 'body'
  | 'source'
  | 'reference'
  | 'date'
  | 'extra'
  | 'keep';

export const JSONL_ROLES: readonly JsonlRole[] = [
  'none',
  'title',
  'body',
  'source',
  'reference',
  'date',
  'extra',
  'keep',
];

/** Roles of which a record has exactly one; the others take any number of keys. */
const SINGLE_ROLES: ReadonlySet<JsonlRole> = new Set(['title', 'source', 'reference', 'date']);

/** The role of each chosen key; keys that are not listed are not indexed. */
export type JsonlRoles = ReadonlyMap<string, JsonlRole>;

/** Whether `entry` is a JSON Lines file the dialog can open. */
export function isJsonlFile(entry: EntrySummary): boolean {
  return entry.kind === 'file' && /\.(jsonl|ndjson)$/i.test(entry.name);
}

/** The roles a stored or suggested mapping describes. */
export function rolesFromMapping(mapping: SemanticJsonlMapping): JsonlRoles {
  const roles = new Map<string, JsonlRole>();
  const single: readonly [string | null | undefined, JsonlRole][] = [
    [mapping.title, 'title'],
    [mapping.source, 'source'],
    [mapping.reference, 'reference'],
    [mapping.date, 'date'],
  ];
  for (const [key, role] of single) if (key != null) roles.set(key, role);
  for (const key of mapping.body ?? []) roles.set(key, 'body');
  for (const key of mapping.extra ?? []) roles.set(key, 'extra');
  for (const key of mapping.keep ?? []) roles.set(key, 'keep');
  return roles;
}

/**
 * Gives `key` a role. A key has one role, and a single-valued role (title, source, reference,
 * date) moves to the key chosen last.
 */
export function assignRole(roles: JsonlRoles, key: string, role: JsonlRole): JsonlRoles {
  const next = new Map(roles);
  if (SINGLE_ROLES.has(role)) {
    for (const [other, current] of next) if (current === role) next.delete(other);
  }
  if (role === 'none') next.delete(key);
  else next.set(key, role);
  return next;
}

/** The mapping the roles describe; body and extra keys keep the order of `keyOrder`. */
export function mappingFromRoles(
  roles: JsonlRoles,
  keyOrder: readonly string[],
): SemanticJsonlMapping {
  const keysOf = (role: JsonlRole): string[] => keyOrder.filter((key) => roles.get(key) === role);
  const first = (role: JsonlRole): string | null => keysOf(role)[0] ?? null;
  return {
    title: first('title'),
    body: keysOf('body'),
    source: first('source'),
    reference: first('reference'),
    date: first('date'),
    extra: keysOf('extra'),
    keep: keysOf('keep'),
  };
}

/** A mapping is usable once it names a title or at least one body key. */
export function canIndex(roles: JsonlRoles): boolean {
  for (const role of roles.values()) if (role === 'title' || role === 'body') return true;
  return false;
}

/** Keys of binary data cannot be indexed, so the dialog offers no role for them. */
export function isIndexableKey(key: SemanticJsonlKey): boolean {
  return key.kind !== 'binary';
}
