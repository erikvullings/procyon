import type {
  Location,
  Operation,
  OperationState,
  PhotoCluster,
  PhotoClusters,
} from '../../models';
import { childLocation } from '../snapshots/snapshot-state';

/** The operations the "create folders" step needs; the operations controller provides them. */
export interface ClusterOperations {
  createDirectory(location: Location, name: string, intermediates: boolean): Promise<Operation>;
  move(sources: readonly Location[], destination: Location): Promise<Operation | undefined>;
  listOperations(): Promise<readonly Operation[]>;
}

/** One folder to make and the photos that move into it. */
export interface ClusterFolderPlan {
  readonly name: string;
  readonly photos: readonly Location[];
}

/** Tags used in a folder name. */
const TAGS_IN_NAME = 3;
/** Longest folder name, so a name stays valid on every file system. */
const MAX_NAME_LENGTH = 80;
// biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are what is removed
const UNSAFE_NAME_CHARS = /[\u0000-\u001f<>:"/\\|?*]/gu;

/** A folder name from a cluster's top tags; "Group N" when it has none. */
export function clusterBaseName(cluster: PhotoCluster): string {
  const tags = cluster.topTags
    .map((tag) => tag.replace(UNSAFE_NAME_CHARS, ' ').replace(/\s+/gu, ' ').trim())
    .filter((tag) => tag !== '')
    .slice(0, TAGS_IN_NAME);
  const name = tags
    .join(', ')
    .slice(0, MAX_NAME_LENGTH)
    .trim()
    .replace(/[. ]+$/u, '');
  return name === '' ? `Group ${cluster.index + 1}` : name;
}

/**
 * Names the clusters' folders from their top tags. A name already taken (compared without
 * regard to case, as some file systems do) becomes "name (2)", "name (3)", and so on.
 */
export function uniqueFolderNames(bases: readonly string[]): string[] {
  const taken = new Set<string>();
  return bases.map((base) => {
    let name = base;
    for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${base} (${n})`;
    taken.add(name.toLowerCase());
    return name;
  });
}

/** One folder plan per cluster, in cluster order, each holding the cluster's photos. */
export function planClusterFolders(result: PhotoClusters): ClusterFolderPlan[] {
  const names = uniqueFolderNames(result.clusters.map(clusterBaseName));
  return result.clusters
    .map((cluster, position) => ({
      name: names[position] ?? `Group ${cluster.index + 1}`,
      photos: result.points
        .filter((point) => point.cluster === cluster.index)
        .map((point) => point.location),
    }))
    .filter((plan) => plan.photos.length > 0);
}

const ACTIVE_STATES: ReadonlySet<OperationState> = new Set([
  'queued',
  'planning',
  'running',
  'paused',
  'waitingForConflictResolution',
  'cancelling',
]);
const POLL_MS = 400;
const WAIT_LIMIT_MS = 120_000;

/** Resolves once the operation is no longer active (finished, failed or unknown). */
async function waitUntilSettled(ops: ClusterOperations, id: string): Promise<void> {
  const started = Date.now();
  for (;;) {
    const listed = await ops.listOperations();
    const current = listed.find((operation) => operation.id === id);
    if (current === undefined || !ACTIVE_STATES.has(current.state)) return;
    if (Date.now() - started > WAIT_LIMIT_MS) return;
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
  }
}

/**
 * Creates `<folder>/<name>` for each plan and moves its photos in. A move waits for its folder,
 * so a photo never lands before its folder exists. Returns how many photos were queued to move.
 */
export async function applyClusterFolders(
  plans: readonly ClusterFolderPlan[],
  folder: Location,
  ops: ClusterOperations,
  onProgress?: (done: number, total: number) => void,
): Promise<number> {
  const total = plans.reduce((sum, plan) => sum + plan.photos.length, 0);
  let queued = 0;
  onProgress?.(0, total);
  for (const plan of plans) {
    const created = await ops.createDirectory(folder, plan.name, true);
    await waitUntilSettled(ops, created.id);
    await ops.move(plan.photos, childLocation(folder, plan.name));
    queued += plan.photos.length;
    onProgress?.(queued, total);
  }
  return queued;
}
