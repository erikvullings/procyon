import type { DiskUsageChange, DiskUsageComparison, DiskUsageNode } from '../../models';
import type { Rgb } from './file-type-colours';

/** A comparison indexed for the view: what changed, per entry and per parent folder. */
export interface ComparisonIndex {
  /** Bytes now minus bytes in the saved scan; `0` for an entry that did not change. */
  delta(node: DiskUsageNode): number;
  /** Entries of the saved scan that are gone from `folder`, as zero-byte nodes. */
  removedFrom(folder: DiskUsageNode): readonly DiskUsageNode[];
  /** The bytes the entry had when the scan was saved. */
  previousBytes(node: DiskUsageNode): number;
}

const trimSlash = (uri: string): string => uri.replace(/\/+$/u, '');

export function indexComparison(comparison: DiskUsageComparison): ComparisonIndex {
  const byUri = new Map<string, DiskUsageChange>();
  const removed = new Map<string, DiskUsageNode[]>();
  for (const change of comparison.changes) {
    const uri = trimSlash(change.location.uri);
    byUri.set(uri, change);
    if (change.currentBytes !== 0 || change.previousBytes === 0) continue;
    const parent = uri.slice(0, uri.lastIndexOf('/'));
    const siblings = removed.get(parent) ?? [];
    siblings.push({
      name: change.name,
      location: change.location,
      kind: change.kind,
      logicalBytes: 0,
      physicalBytes: 0,
      collapsed: true,
      children: [],
    });
    removed.set(parent, siblings);
  }
  // The sum of small files shares its folder's location, so it never has a change of its own.
  const changeOf = (node: DiskUsageNode): DiskUsageChange | undefined => {
    const change = byUri.get(trimSlash(node.location.uri));
    return change?.name === node.name ? change : undefined;
  };
  return {
    delta: (node) => {
      const change = changeOf(node);
      return change === undefined ? 0 : change.currentBytes - change.previousBytes;
    },
    previousBytes: (node) => changeOf(node)?.previousBytes ?? node.physicalBytes,
    removedFrom: (folder) => removed.get(trimSlash(folder.location.uri)) ?? [],
  };
}

export interface GrowthColours {
  readonly grew: Rgb;
  readonly shrank: Rgb;
  readonly unchanged: Rgb;
}

export const GROWTH_COLOURS: GrowthColours = {
  grew: [198, 78, 66],
  shrank: [72, 150, 92],
  unchanged: [132, 132, 140],
};

export function growthColour(index: ComparisonIndex, node: DiskUsageNode): Rgb {
  const delta = index.delta(node);
  if (delta > 0) return GROWTH_COLOURS.grew;
  return delta < 0 ? GROWTH_COLOURS.shrank : GROWTH_COLOURS.unchanged;
}
