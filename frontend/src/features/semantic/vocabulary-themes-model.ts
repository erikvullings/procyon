import type { VocabularyConceptTheme } from '../../models';

/** A concept with the narrower concepts shown beneath it. */
export interface ConceptNode {
  readonly concept: VocabularyConceptTheme;
  readonly children: readonly ConceptNode[];
}

const bySize = (left: VocabularyConceptTheme, right: VocabularyConceptTheme): number =>
  right.chunkCount - left.chunkCount ||
  right.documentCount - left.documentCount ||
  left.label.localeCompare(right.label);

/**
 * Arranges concepts into their broader/narrower tree, largest first at every level.
 *
 * Top concepts are those without a broader concept in the list. A concept with several
 * broader concepts appears under each (SKOS allows polyhierarchy); a cycle is cut where it
 * would repeat an ancestor, so the result is always finite.
 */
export function buildConceptTree(concepts: readonly VocabularyConceptTheme[]): ConceptNode[] {
  const byUri = new Map(concepts.map((concept) => [concept.conceptUri, concept]));
  const children = new Map<string, VocabularyConceptTheme[]>();
  for (const concept of concepts) {
    for (const parent of concept.broader) {
      if (!byUri.has(parent)) continue;
      children.set(parent, [...(children.get(parent) ?? []), concept]);
    }
  }
  const build = (concept: VocabularyConceptTheme, path: ReadonlySet<string>): ConceptNode => {
    const next = new Set(path).add(concept.conceptUri);
    return {
      concept,
      children: (children.get(concept.conceptUri) ?? [])
        .filter((child) => !next.has(child.conceptUri))
        .sort(bySize)
        .map((child) => build(child, next)),
    };
  };
  const tops = concepts.filter((concept) => !concept.broader.some((parent) => byUri.has(parent)));
  // A pure cycle has no top concept; fall back to listing everything flat rather than nothing.
  return (tops.length > 0 ? tops : [...concepts]).sort(bySize).map((top) => build(top, new Set()));
}

/** Share of the analysed documents that carry the concept, as a whole percentage. */
export function documentSharePercent(documents: number, total: number): number {
  return total <= 0 ? 0 : Math.round((documents / total) * 100);
}

/** Whether any concept matched anything. */
export function hasMatches(concepts: readonly VocabularyConceptTheme[]): boolean {
  return concepts.some((concept) => concept.chunkCount > 0);
}
