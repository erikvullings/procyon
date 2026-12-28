import type { EntrySummary, Location } from '../../models';
import { parentLocation } from '../navigation/navigation';

/** Cached expansion/children state for the directory-tree sidebar (task 0139), keyed by
 * location URI. Kept as a plain immutable value so `app-shell.ts` can hold it as ordinary
 * component state, the same way `terminal-state.ts`'s open-drawer set is held. */
export interface TreeChildrenState {
  readonly expanded: ReadonlySet<string>;
  readonly childrenByUri: Readonly<Record<string, readonly EntrySummary[]>>;
  readonly loadingUris: ReadonlySet<string>;
  readonly errorByUri: Readonly<Record<string, string>>;
}

export function createTreeChildrenState(): TreeChildrenState {
  return {
    expanded: new Set(),
    childrenByUri: {},
    loadingUris: new Set(),
    errorByUri: {},
  };
}

/** Marks `uri` expanded/collapsed without touching any cached children. */
export function withExpanded(
  state: TreeChildrenState,
  uri: string,
  expanded: boolean,
): TreeChildrenState {
  const next = new Set(state.expanded);
  if (expanded) {
    next.add(uri);
  } else {
    next.delete(uri);
  }
  return { ...state, expanded: next };
}

/** Caches a node's freshly-fetched children and marks it expanded, loaded, and error-free. */
export function withChildren(
  state: TreeChildrenState,
  uri: string,
  children: readonly EntrySummary[],
): TreeChildrenState {
  const loadingUris = new Set(state.loadingUris);
  loadingUris.delete(uri);
  const { [uri]: _removedError, ...errorByUri } = state.errorByUri;
  return {
    ...withExpanded(state, uri, true),
    childrenByUri: { ...state.childrenByUri, [uri]: children },
    loadingUris,
    errorByUri,
  };
}

export function withLoading(
  state: TreeChildrenState,
  uri: string,
  loading: boolean,
): TreeChildrenState {
  const next = new Set(state.loadingUris);
  if (loading) {
    next.add(uri);
  } else {
    next.delete(uri);
  }
  return { ...state, loadingUris: next };
}

/** Records a failed fetch and collapses the node back, so it doesn't render as expanded with
 * stale/absent children. */
export function withError(
  state: TreeChildrenState,
  uri: string,
  message: string,
): TreeChildrenState {
  const loadingUris = new Set(state.loadingUris);
  loadingUris.delete(uri);
  return {
    ...withExpanded(state, uri, false),
    loadingUris,
    errorByUri: { ...state.errorByUri, [uri]: message },
  };
}

/** Replaces an already-listed folder's children after it changed on disk, without touching
 * whether it is expanded. A renamed subfolder (same entry id, new URI) keeps the expansion of
 * itself and everything under it; a removed one is forgotten. */
export function withRefreshedChildren(
  state: TreeChildrenState,
  uri: string,
  children: readonly EntrySummary[],
): TreeChildrenState {
  const current = new Map(children.map((child) => [child.id, child.location.uri]));
  const currentUris = new Set(current.values());
  let expanded = [...state.expanded];
  const childrenByUri = { ...state.childrenByUri, [uri]: children };
  const errorByUri = { ...state.errorByUri };
  delete errorByUri[uri];
  for (const previous of state.childrenByUri[uri] ?? []) {
    const oldUri = previous.location.uri;
    if (currentUris.has(oldUri)) continue;
    const newUri = current.get(previous.id);
    const under = (candidate: string): boolean =>
      candidate === oldUri || candidate.startsWith(`${oldUri}/`);
    expanded = expanded.flatMap((candidate) => {
      if (!under(candidate)) return [candidate];
      return newUri === undefined ? [] : [`${newUri}${candidate.slice(oldUri.length)}`];
    });
    // Listings below the old URI are stale; expanded rows are listed again when they show.
    for (const cached of Object.keys(childrenByUri).filter(under)) delete childrenByUri[cached];
    for (const failed of Object.keys(errorByUri).filter(under)) delete errorByUri[failed];
  }
  const loadingUris = new Set(state.loadingUris);
  loadingUris.delete(uri);
  return { expanded: new Set(expanded), childrenByUri, loadingUris, errorByUri };
}

/** One row of the tree's flattened, currently-visible node list — the shape rendering and
 * windowing operate over, since a nested tree's visible rows are not a fixed structure. */
export interface FlatTreeNode {
  readonly location: Location;
  readonly name: string;
  readonly depth: number;
  /** Identifies the row: the same folder can show in more than one group. */
  readonly key: string;
  /** A heading over fixed locations, not a folder. */
  readonly group: boolean;
  /** A root, group or group member: it cannot be dragged away. */
  readonly fixed: boolean;
  readonly expanded: boolean;
  readonly loading: boolean;
  readonly error: string | undefined;
  /** `undefined` until the node's children have been fetched at least once. */
  readonly hasChildren: boolean | undefined;
}

export interface TreeNodeInput {
  readonly location: Location;
  readonly name: string;
  /** Set for a group, whose members are known up front instead of listed. */
  readonly children?: readonly TreeNodeInput[];
}

/** Flattens the tree under `roots` into the list of currently-visible rows: each root, plus
 * (recursively) the children of every expanded ancestor. Collapsed or not-yet-loaded nodes
 * contribute no further rows — nothing beyond what a user expanded is fetched or rendered. */
export function flattenVisibleTree(
  roots: TreeNodeInput | readonly TreeNodeInput[],
  state: TreeChildrenState,
): FlatTreeNode[] {
  const rows: FlatTreeNode[] = [];
  const keys = new Set<string>();
  const visit = (node: TreeNodeInput, depth: number, key: string, fixed: boolean): void => {
    if (keys.has(key)) return;
    keys.add(key);
    const uri = node.location.uri;
    const group = node.children !== undefined;
    const children = node.children ?? state.childrenByUri[uri];
    const expanded = state.expanded.has(uri);
    rows.push({
      location: node.location,
      name: node.name,
      depth,
      key,
      group,
      fixed,
      expanded,
      loading: state.loadingUris.has(uri),
      error: state.errorByUri[uri],
      hasChildren: children === undefined ? undefined : children.length > 0,
    });
    if (!expanded || children === undefined) return;
    for (const child of children) {
      visit(child, depth + 1, `${key}\n${child.location.uri}`, group);
    }
  };
  for (const root of 'location' in roots ? [roots] : roots) {
    visit(root, 0, root.location.uri, true);
  }
  return rows;
}

/** Returns `target`'s ancestor chain from its immediate parent up to (and including) `root`,
 * ordered root-first — the sequence of nodes the tree sidebar must expand, in order, so
 * `target` becomes visible. Empty when `target` already equals `root`. Stops at the first
 * fixed point of {@link parentLocation} (a provider root) even if it is reached before `root`,
 * so a target outside `root`'s subtree still yields a terminating (if incomplete) chain rather
 * than never returning. */
export function ancestorChain(root: Location, target: Location): readonly Location[] {
  if (target.uri === root.uri) return [];
  const chain: Location[] = [];
  let current = target;
  for (;;) {
    const parent = parentLocation(current);
    if (parent.uri === current.uri) break;
    if (parent.uri === root.uri) break;
    chain.push(parent);
    current = parent;
  }
  return chain.reverse();
}
