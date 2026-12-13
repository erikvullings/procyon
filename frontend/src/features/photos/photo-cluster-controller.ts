import type { PhotosClient } from '../../api/client/photos-client';
import type {
  EntrySummary,
  Location,
  PhotoClusterOptions,
  PhotoClusterPoint,
  PhotoClusters,
} from '../../models';
import { resolvePreviewKind } from '../preview/content-preview';
import {
  applyClusterFolders,
  type ClusterFolderPlan,
  type ClusterOperations,
  planClusterFolders,
} from './photo-cluster-apply';

/** The folder's last name, decoded, for the dialog title. */
export function folderNameOf(location: Location): string {
  let decoded = location.uri;
  try {
    decoded = decodeURIComponent(location.uri);
  } catch {
    // Keep the raw form when it is not valid percent-encoding.
  }
  return (
    decoded
      .split('/')
      .filter((part) => part !== '')
      .pop() ?? decoded
  );
}

/** Most photos grouped in one run (the application's limit). */
export const MAX_CLUSTER_PHOTOS = 5000;

/** What a person starts with: photos grouped mostly by what they show, a little by tags and date. */
export const DEFAULT_CLUSTER_OPTIONS: PhotoClusterOptions = {
  minClusters: 2,
  maxClusters: 12,
  imageWeight: 1,
  tagWeight: 0.5,
  timeWeight: 0.5,
  locationWeight: 0.5,
};

/** running: the worker clusters the photos · ready: the map is shown · failed: see `error`. */
export type ClusterPhase = 'idle' | 'running' | 'ready' | 'failed';

/** idle: nothing made yet · applying: folders are made and photos moved · applied · failed. */
export type FoldersPhase = 'idle' | 'applying' | 'applied' | 'failed';

export interface ClusterState {
  readonly visible: boolean;
  /** The folder that was grouped; the group folders are made inside it. */
  readonly folder: Location | undefined;
  readonly foldersPhase: FoldersPhase;
  readonly foldersDone: number;
  readonly foldersTotal: number;
  readonly foldersError: string | undefined;
  readonly phase: ClusterPhase;
  readonly folderName: string;
  readonly photos: readonly Location[];
  /** Photos of the folder beyond the limit, left out. */
  readonly truncated: boolean;
  readonly options: PhotoClusterOptions;
  readonly result: PhotoClusters | undefined;
  /** The cluster whose photos are listed and highlighted on the map. */
  readonly selectedCluster: number | undefined;
  /** The point under the pointer, or the last one picked. */
  readonly focused: PhotoClusterPoint | undefined;
  readonly error: string | undefined;
}

export interface PhotoClusterDeps {
  readonly client: Pick<PhotosClient, 'getPhotoClusters'>;
  /** Without it the groups cannot be turned into folders (no "create folders" action). */
  readonly ops?: () => ClusterOperations;
  readonly notify: () => void;
}

const IDLE: ClusterState = {
  visible: false,
  folder: undefined,
  foldersPhase: 'idle',
  foldersDone: 0,
  foldersTotal: 0,
  foldersError: undefined,
  phase: 'idle',
  folderName: '',
  photos: [],
  truncated: false,
  options: DEFAULT_CLUSTER_OPTIONS,
  result: undefined,
  selectedCluster: undefined,
  focused: undefined,
  error: undefined,
};

/** Keeps the cluster range sane: at least 1, and the maximum never below the minimum. */
export function normalisedOptions(options: PhotoClusterOptions): PhotoClusterOptions {
  const whole = (value: number, fallback: number): number =>
    Number.isFinite(value) ? Math.max(1, Math.min(200, Math.round(value))) : fallback;
  const weight = (value: number): number =>
    Number.isFinite(value) ? Math.max(0, Math.min(4, value)) : 0;
  const minClusters = whole(options.minClusters, DEFAULT_CLUSTER_OPTIONS.minClusters);
  return {
    minClusters,
    maxClusters: Math.max(minClusters, whole(options.maxClusters, minClusters)),
    imageWeight: weight(options.imageWeight),
    tagWeight: weight(options.tagWeight),
    timeWeight: weight(options.timeWeight),
    locationWeight: weight(options.locationWeight),
  };
}

/** The photos of a folder listing, in listing order, up to the limit. */
export function photosOf(entries: readonly EntrySummary[]): readonly EntrySummary[] {
  return entries.filter((entry) => entry.kind === 'file' && resolvePreviewKind(entry) === 'image');
}

/**
 * The photo cluster map: groups the photos of a folder (what they show, their tags and when they
 * were taken), shows them on a 2D map coloured by group, and lists a group's photos on selection.
 * The grouping itself runs in the backend; this holds the settings, the result and the selection.
 */
export class PhotoClusterController {
  private current: ClusterState = IDLE;
  private abort: AbortController | undefined;
  private runId = 0;

  constructor(private readonly deps: PhotoClusterDeps) {}

  get state(): ClusterState {
    return this.current;
  }

  /** Whether "create folders from these groups" can be offered. */
  get canCreateFolders(): boolean {
    return this.deps.ops !== undefined;
  }

  /** Opens the dialog for the photos among `entries` and groups them with the current settings. */
  start(folder: Location, entries: readonly EntrySummary[]): void {
    this.startWith(
      folder,
      photosOf(entries).map((entry) => entry.location),
    );
  }

  /** Groups `photos` of `folder` (the theme view lists them from the index) and shows the map. */
  startWith(folder: Location, photos: readonly Location[]): void {
    this.set({
      ...IDLE,
      options: this.current.options,
      visible: true,
      folder,
      folderName: folderNameOf(folder),
      photos: photos.slice(0, MAX_CLUSTER_PHOTOS),
      truncated: photos.length > MAX_CLUSTER_PHOTOS,
    });
    void this.run();
  }

  /** Changes the settings; the groups are made again by [`run`]. */
  setOptions(options: Partial<PhotoClusterOptions>): void {
    this.set({ options: { ...this.current.options, ...options } });
  }

  /** Groups the photos with the current settings, replacing an earlier result. */
  async run(): Promise<void> {
    this.abort?.abort();
    const controller = new AbortController();
    this.abort = controller;
    const run = ++this.runId;
    const options = normalisedOptions(this.current.options);
    this.set({
      options,
      phase: 'running',
      error: undefined,
      selectedCluster: undefined,
      focused: undefined,
      foldersPhase: 'idle',
      foldersDone: 0,
      foldersTotal: 0,
      foldersError: undefined,
    });
    try {
      const result = await this.deps.client.getPhotoClusters(
        this.current.photos,
        options,
        controller.signal,
      );
      if (run === this.runId) this.set({ phase: 'ready', result });
    } catch (error) {
      if (run === this.runId) this.set({ phase: 'failed', error: String(error) });
    }
  }

  /** Selects a cluster (its photos are listed and lit up), or clears the selection. */
  selectCluster(cluster: number | undefined): void {
    this.set({ selectedCluster: cluster });
  }

  /** A click on the map: the point's cluster is selected and its photo shown. */
  pick(point: PhotoClusterPoint): void {
    this.set({ selectedCluster: point.cluster, focused: point });
  }

  /** The pointer is over a point (or left the map). */
  hover(point: PhotoClusterPoint | undefined): void {
    this.set({ focused: point ?? this.current.focused });
  }

  /** Every photo of a cluster, in map order. */
  membersOf(cluster: number): readonly PhotoClusterPoint[] {
    return this.current.result?.points.filter((point) => point.cluster === cluster) ?? [];
  }

  /** The folders "Create folders from these groups" would make, named from each group's tags. */
  folderPlan(): readonly ClusterFolderPlan[] {
    const result = this.current.result;
    return result === undefined ? [] : planClusterFolders(result);
  }

  /** Makes `<folder>/<group name>` for each group and moves the group's photos into it. */
  async createFolders(): Promise<void> {
    const { folder, foldersPhase } = this.current;
    const plans = this.folderPlan();
    const ops = this.deps.ops;
    if (
      ops === undefined ||
      folder === undefined ||
      foldersPhase === 'applying' ||
      plans.length === 0
    )
      return;
    this.set({ foldersPhase: 'applying', foldersDone: 0, foldersError: undefined });
    try {
      await applyClusterFolders(plans, folder, ops(), (foldersDone, foldersTotal) =>
        this.set({ foldersDone, foldersTotal }),
      );
      this.set({ foldersPhase: 'applied' });
    } catch (error) {
      this.set({ foldersPhase: 'failed', foldersError: String(error) });
    }
  }

  /** Closes the dialog and stops a running grouping. */
  hide(): void {
    this.abort?.abort();
    this.runId++;
    this.set({ ...IDLE, options: this.current.options });
  }

  private set(patch: Partial<ClusterState>): void {
    this.current = { ...this.current, ...patch };
    this.deps.notify();
  }
}
