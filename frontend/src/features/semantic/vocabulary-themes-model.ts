import type { VocabularyConceptTheme, VocabularyMapPoint } from '../../models';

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

/** A map point carrying the colour group of its concept. */
export interface ConceptMapPoint {
  readonly x: number;
  readonly y: number;
  /** Index of the top-level concept the point's concept sits under; `null` when unmatched. */
  readonly theme: number | null;
  readonly conceptUri: string | undefined;
  readonly passage: VocabularyMapPoint['passage'];
}

/** A colour group of the map: one top-level concept. */
export interface ConceptGroup {
  readonly index: number;
  readonly concept: VocabularyConceptTheme;
  /** Map points of the group, the top concept itself and everything beneath it. */
  readonly pointCount: number;
}

/**
 * Colours the map by top-level concept: with dozens of concepts, one colour each would be
 * unreadable, and the tree beneath a top concept is one family of themes. Groups come largest
 * first (like the tree), only those with points on the map are listed.
 */
export function conceptMap(
  concepts: readonly VocabularyConceptTheme[],
  points: readonly VocabularyMapPoint[],
): { readonly points: ConceptMapPoint[]; readonly groups: ConceptGroup[] } {
  const tree = buildConceptTree(concepts);
  const groupOf = new Map<string, number>();
  tree.forEach((top, index) => {
    const visit = (node: ConceptNode): void => {
      // A concept under several tops belongs to the largest, i.e. the first visited.
      if (!groupOf.has(node.concept.conceptUri)) groupOf.set(node.concept.conceptUri, index);
      for (const child of node.children) visit(child);
    };
    visit(top);
  });
  const counts = new Map<number, number>();
  const placed = points.map((point): ConceptMapPoint => {
    const theme =
      point.conceptUri === undefined || point.conceptUri === null
        ? null
        : (groupOf.get(point.conceptUri) ?? null);
    if (theme !== null) counts.set(theme, (counts.get(theme) ?? 0) + 1);
    return {
      x: point.x,
      y: point.y,
      theme,
      conceptUri: point.conceptUri ?? undefined,
      passage: point.passage,
    };
  });
  const groups = tree.flatMap((top, index) => {
    const pointCount = counts.get(index) ?? 0;
    return pointCount === 0 ? [] : [{ index, concept: top.concept, pointCount }];
  });
  return { points: placed, groups };
}
