import { describe, expect, it } from 'vitest';
import type { VocabularyConceptTheme, VocabularyMapPoint } from '../../models';
import {
  buildConceptTree,
  conceptMap,
  documentSharePercent,
  hasMatches,
} from './vocabulary-themes-model';

const concept = (
  uri: string,
  chunkCount: number,
  broader: string[] = [],
): VocabularyConceptTheme => ({
  conceptUri: uri,
  label: uri,
  broader,
  chunkCount,
  documentCount: chunkCount,
  ownChunkCount: chunkCount,
  ownDocumentCount: chunkCount,
  share: 0,
  maxConfidence: 0,
  passages: [],
  sourceIds: [],
  sourcesTruncated: false,
});

describe('buildConceptTree', () => {
  it('nests narrower concepts and orders every level by size', () => {
    const tree = buildConceptTree([
      concept('small', 1),
      concept('big', 9),
      concept('child-a', 2, ['big']),
      concept('child-b', 5, ['big']),
    ]);
    expect(tree.map((node) => node.concept.conceptUri)).toEqual(['big', 'small']);
    expect(tree[0]?.children.map((node) => node.concept.conceptUri)).toEqual([
      'child-b',
      'child-a',
    ]);
  });

  it('shows a concept with two broader concepts under both', () => {
    const tree = buildConceptTree([
      concept('a', 3),
      concept('b', 2),
      concept('shared', 1, ['a', 'b']),
    ]);
    expect(tree.flatMap((node) => node.children.map((child) => child.concept.conceptUri))).toEqual([
      'shared',
      'shared',
    ]);
  });

  it('treats a broader concept outside the list as no parent and survives cycles', () => {
    expect(buildConceptTree([concept('x', 1, ['elsewhere'])])).toHaveLength(1);
    const cyclic = buildConceptTree([concept('p', 2, ['q']), concept('q', 1, ['p'])]);
    expect(cyclic.length).toBeGreaterThan(0);
    expect(cyclic[0]?.children[0]?.children).toHaveLength(0);
  });
});

describe('helpers', () => {
  it('computes shares and matches', () => {
    expect(documentSharePercent(1, 4)).toBe(25);
    expect(documentSharePercent(1, 0)).toBe(0);
    expect(hasMatches([concept('a', 0)])).toBe(false);
    expect(hasMatches([concept('a', 1)])).toBe(true);
  });
});

describe('conceptMap', () => {
  const point = (conceptUri: string | null, x: number): VocabularyMapPoint => ({
    x,
    y: 0,
    conceptUri,
    passage: {
      chunkId: `c${x}`,
      sourceId: 's',
      sourcePosition: 0,
      sectionPath: [],
      provenance: '',
      excerpt: '',
      title: '',
    },
  });

  it('colours a point by its top-level concept and leaves unmatched points uncoloured', () => {
    const concepts = [
      concept('big', 9),
      concept('child', 5, ['big']),
      concept('small', 1),
      concept('empty', 0),
    ];
    const { points, groups } = conceptMap(concepts, [
      point('child', 0),
      point('big', 0.1),
      point('small', 0.2),
      point(null, 0.3),
      point('gone', 0.4),
    ]);
    expect(points.map((p) => p.theme)).toEqual([0, 0, 1, null, null]);
    expect(groups.map((g) => [g.concept.conceptUri, g.pointCount])).toEqual([
      ['big', 2],
      ['small', 1],
    ]);
  });
});
