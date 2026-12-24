import { t } from '../../i18n';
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

/** Typed facet choices available in the JSONL mapping dialog. */
export type JsonlFacetType = 'date' | 'text' | 'number' | 'category';

/** The automatic facet state for a key, including overlapping standard roles. */
export type JsonlAutomaticFacet = JsonlFacetType | 'multiple';

/** The facet type configured for each JSON key. */
export type JsonlFacetTypes = ReadonlyMap<string, JsonlFacetType>;

/** Mapping fields that name exactly one key; a key may still have other roles. */
const SINGLE_ROLES: ReadonlySet<JsonlRole> = new Set(['title', 'source', 'reference', 'date']);

/** All roles of each chosen key; keys that are not listed are not indexed. */
export type JsonlRoles = ReadonlyMap<string, ReadonlySet<JsonlRole>>;

/** Returns the roles assigned to one key, including legacy overlapping roles. */
export function rolesForKey(roles: JsonlRoles, key: string): ReadonlySet<JsonlRole> {
  return roles.get(key) ?? new Set<JsonlRole>();
}

/** Whether `entry` is a JSON Lines file the dialog can open. */
export function isJsonlFile(entry: EntrySummary): boolean {
  return entry.kind === 'file' && /\.(jsonl|ndjson)$/i.test(entry.name);
}

/** The roles a stored or suggested mapping describes. */
export function rolesFromMapping(mapping: SemanticJsonlMapping): JsonlRoles {
  const roles = new Map<string, Set<JsonlRole>>();
  const add = (key: string | null | undefined, role: JsonlRole): void => {
    if (key == null) return;
    const assigned = roles.get(key) ?? new Set<JsonlRole>();
    assigned.add(role);
    roles.set(key, assigned);
  };
  const single: readonly [string | null | undefined, JsonlRole][] = [
    [mapping.title, 'title'],
    [mapping.source, 'source'],
    [mapping.reference, 'reference'],
    [mapping.date, 'date'],
  ];
  for (const [key, role] of single) add(key, role);
  for (const key of mapping.body ?? []) add(key, 'body');
  for (const key of mapping.extra ?? []) add(key, 'extra');
  for (const key of mapping.keep ?? []) add(key, 'keep');
  return roles;
}

/** The automatic facet type for a standard mapping role. */
export function automaticFacetType(role: JsonlRole | undefined): JsonlFacetType | undefined {
  switch (role) {
    case 'date':
      return 'date';
    case 'source':
      return 'category';
    case 'reference':
      return 'text';
    default:
      return undefined;
  }
}

/** The automatic facet state for a key; overlapping standard roles produce multiple facets. */
export function automaticFacetTypeForRoles(
  roles: ReadonlySet<JsonlRole> | undefined,
): JsonlAutomaticFacet | undefined {
  let automatic: JsonlFacetType | undefined;
  for (const role of roles ?? []) {
    const type = automaticFacetType(role);
    if (type === undefined) continue;
    if (automatic !== undefined) return 'multiple';
    automatic = type;
  }
  return automatic;
}

/** Reads the optional typed facet configuration from a mapping. */
export function facetsFromMapping(mapping: SemanticJsonlMapping): JsonlFacetTypes {
  const facets = new Map<string, JsonlFacetType>();
  for (const [key, type] of mapping.facets ?? []) facets.set(key, type);
  return facets;
}

/** Changes one key's facet type, or removes it with `none`. */
export function assignFacetType(
  facets: JsonlFacetTypes,
  key: string,
  type: JsonlFacetType | 'none',
): JsonlFacetTypes {
  const next = new Map(facets);
  if (type === 'none') next.delete(key);
  else next.set(key, type);
  return next;
}

/** Replaces one key's complete role set without dropping unrelated roles from other keys. */
export function assignRoles(
  roles: JsonlRoles,
  key: string,
  selected: readonly JsonlRole[],
): JsonlRoles {
  const next = new Map<string, Set<JsonlRole>>();
  for (const [other, current] of roles) next.set(other, new Set(current));
  const assigned = new Set<JsonlRole>(selected);
  assigned.delete('none');
  if (selected.includes('none') || assigned.size === 0) {
    next.delete(key);
    return next;
  }
  for (const role of SINGLE_ROLES) {
    if (!assigned.has(role)) continue;
    for (const [other, current] of next) {
      if (other === key) continue;
      current.delete(role);
      if (current.size === 0) next.delete(other);
    }
  }
  next.set(key, assigned);
  return next;
}

/**
 * Adds one role to `key`, preserving its other roles. A single-valued role (title, source,
 * reference, date) also moves to the key chosen last; `none` clears the key's complete role set.
 */
export function assignRole(roles: JsonlRoles, key: string, role: JsonlRole): JsonlRoles {
  return assignRoles(roles, key, role === 'none' ? [] : [...rolesForKey(roles, key), role]);
}

/** The mapping the roles describe; body and extra keys keep the order of `keyOrder`. */
export function mappingFromRoles(
  roles: JsonlRoles,
  keyOrder: readonly string[],
  facetTypes: JsonlFacetTypes = new Map(),
): SemanticJsonlMapping {
  const keysOf = (role: JsonlRole): string[] =>
    keyOrder.filter((key) => rolesForKey(roles, key).has(role));
  const first = (role: JsonlRole): string | null => keysOf(role)[0] ?? null;
  const facets = keyOrder.flatMap((key): [string, JsonlFacetType][] => {
    const type = facetTypes.get(key);
    const automatic = automaticFacetTypeForRoles(rolesForKey(roles, key));
    return type === undefined || type === automatic ? [] : [[key, type]];
  });
  const mapping: SemanticJsonlMapping = {
    title: first('title'),
    body: keysOf('body'),
    source: first('source'),
    reference: first('reference'),
    date: first('date'),
    extra: keysOf('extra'),
    keep: keysOf('keep'),
  };
  if (facets.length > 0) mapping.facets = facets;
  return mapping;
}

/** Returns a user-facing error for ambiguous or content-dropping mappings. */
export function mappingValidationError(mapping: SemanticJsonlMapping): string | undefined {
  const body = mapping.body ?? [];
  const extra = mapping.extra ?? [];
  const searchable = new Set<string>([...body, ...extra]);
  if (mapping.title != null) searchable.add(mapping.title);
  const standard = [
    ['published_at', mapping.date],
    ['source', mapping.source],
    ['reference', mapping.reference],
  ] as const;
  const canonicalKeys = new Set(['published_at', 'source', 'reference']);
  const customKeys = new Set<string>();
  for (const [key] of mapping.facets ?? []) {
    if (
      [...key].some((character) => {
        const code = character.codePointAt(0) ?? 0;
        return code <= 0x1f || code === 0x7f;
      })
    ) {
      return t('jsonlIndex', 'facetKeyControlCharacter');
    }
    if (customKeys.has(key)) return t('jsonlIndex', 'facetKeyConfiguredMoreThanOnce');
    customKeys.add(key);
    if (searchable.has(key)) {
      return t('jsonlIndex', 'facetKeySearchableConflict');
    }
    const matching = standard.filter(([, source]) => source === key);
    if (matching.length > 1) return t('jsonlIndex', 'facetKeyOverlappingStandardMappings');
    if (matching.length === 1) {
      const output = matching[0]?.[0];
      if (output === undefined) continue;
      if (canonicalKeys.has(key) && output !== key) {
        return t('jsonlIndex', 'facetKeyCanonicalCollision');
      }
      continue;
    }
    if (standard.some(([output, source]) => output === key && source != null)) {
      return t('jsonlIndex', 'facetKeyCanonicalCollision');
    }
  }
  return undefined;
}

/** A mapping is usable once it names a title or at least one body key. */
export function canIndex(roles: JsonlRoles): boolean {
  for (const assigned of roles.values()) {
    if (assigned.has('title') || assigned.has('body')) return true;
  }
  return false;
}

/** Keys of binary data cannot be indexed, so the dialog offers no role for them. */
export function isIndexableKey(key: SemanticJsonlKey): boolean {
  return key.kind !== 'binary';
}
