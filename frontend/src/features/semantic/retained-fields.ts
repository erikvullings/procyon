/** A record value kept for display beside a passage, not indexed (task 0457). */
export interface RetainedField {
  readonly key: string;
  readonly value: string;
}

/**
 * The retained fields in serialized structural provenance. Provenance nests (`exact`, `span`),
 * so the first `retained` list found anywhere in it wins.
 */
export function retainedFieldsOf(provenance: string): readonly RetainedField[] {
  if (provenance === '' || !provenance.includes('retained')) return [];
  const find = (value: unknown, depth: number): readonly RetainedField[] | undefined => {
    if (depth > 6) return undefined;
    if (typeof value === 'string') {
      try {
        return find(JSON.parse(value), depth + 1);
      } catch {
        return undefined;
      }
    }
    if (value === null || typeof value !== 'object') return undefined;
    const node = value as Record<string, unknown>;
    if (Array.isArray(node.retained)) {
      return node.retained.filter(
        (field): field is RetainedField =>
          field !== null &&
          typeof field === 'object' &&
          typeof (field as RetainedField).key === 'string' &&
          typeof (field as RetainedField).value === 'string',
      );
    }
    for (const child of Object.values(node)) {
      const found = find(child, depth + 1);
      if (found !== undefined) return found;
    }
    return undefined;
  };
  try {
    return find(provenance, 0) ?? [];
  } catch {
    return [];
  }
}
