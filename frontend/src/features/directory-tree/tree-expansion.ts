import type { TreeExpansion } from '../../models/settings';

/** Mirrors `fm_settings::MAX_TREE_ROOTS` and `MAX_TREE_EXPANDED`. */
export const MAX_TREE_ROOTS = 32;
export const MAX_TREE_EXPANDED = 500;

export function rememberedUris(
  remembered: readonly TreeExpansion[],
  root: string,
): readonly string[] {
  return remembered.find((entry) => entry.root === root)?.uris ?? [];
}

/** Names inside an encrypted folder are private, so nothing about it is saved. */
const isEncrypted = (uri: string): boolean => uri.includes('vault://');

/** The URIs of `expanded` in the form they are saved in. */
export function expansionToSave(expanded: ReadonlySet<string>): readonly string[] {
  return [...expanded]
    .filter((uri) => !isEncrypted(uri))
    .sort()
    .slice(0, MAX_TREE_EXPANDED);
}

/** Whether listing `uri` may connect to another computer. */
export function isRemoteUri(uri: string): boolean {
  return !/^(?:archive:\/\/)?(?:file|mock|tree-group):/u.test(uri);
}

/** Whether `uri` lies below the folder `ancestor`. */
export function isBelow(uri: string, ancestor: string): boolean {
  return uri.startsWith(ancestor.endsWith('/') ? ancestor : `${ancestor}/`);
}

/** `remembered` with `root`'s list replaced and moved last. */
export function withRememberedUris(
  remembered: readonly TreeExpansion[],
  root: string,
  expanded: ReadonlySet<string>,
): TreeExpansion[] {
  const others = remembered.filter((entry) => entry.root !== root && !isEncrypted(entry.root));
  const uris = isEncrypted(root) ? [] : expansionToSave(expanded);
  return (uris.length === 0 ? others : [...others, { root, uris }]).slice(-MAX_TREE_ROOTS);
}
