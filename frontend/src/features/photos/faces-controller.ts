import type { PhotosClient } from '../../api/client/photos-client';
import { errorText, t } from '../../i18n';
import type { FaceCluster, FacePack, FacesComponentStatus } from '../../models';

export type FacesClient = Pick<
  PhotosClient,
  | 'getFacesComponent'
  | 'enableFaces'
  | 'installFaces'
  | 'removeFacesComponent'
  | 'listFaceClusters'
  | 'nameFaceCluster'
  | 'mergeFaceClusters'
  | 'splitFaceCluster'
  | 'rejectFaces'
  | 'getFaceCrop'
>;

export const CLUSTER_PAGE_SIZE = 200;

export type FacesBusy = 'loading' | 'enable' | 'install' | 'remove' | 'edit';

export interface FacesState {
  readonly status: FacesComponentStatus | undefined;
  readonly busy: FacesBusy | undefined;
  readonly error: string | undefined;
  readonly notice: string | undefined;
  /** The pack the person is looking at while turning faces on. */
  readonly pack: FacePack;
  readonly licenceAccepted: boolean;
  readonly confirmRemove: boolean;
  readonly clusters: readonly FaceCluster[];
  readonly clusterTotal: number;
  /** Clusters ticked for a merge, in the order they were ticked. */
  readonly selectedClusters: readonly number[];
  /** The cluster whose faces are shown, if any. */
  readonly openClusterId: number | undefined;
  /** Faces ticked for a split or a reject. */
  readonly selectedFaces: readonly string[];
}

export const INITIAL_FACES_STATE: FacesState = {
  status: undefined,
  busy: undefined,
  error: undefined,
  notice: undefined,
  pack: 'default',
  licenceAccepted: false,
  confirmRemove: false,
  clusters: [],
  clusterTotal: 0,
  selectedClusters: [],
  openClusterId: undefined,
  selectedFaces: [],
};

/** Faces are ready to use: turned on and installed. */
export function facesReady(status: FacesComponentStatus | undefined): boolean {
  return (
    status?.enabled !== undefined &&
    status.enabled !== null &&
    status.installed !== undefined &&
    status.installed !== null
  );
}

export interface FacesController {
  state(): FacesState;
  refresh(): Promise<void>;
  choosePack(pack: FacePack): void;
  setLicenceAccepted(accepted: boolean): void;
  /** Turns the chosen pack on and downloads its models. */
  turnOn(): Promise<void>;
  askRemove(ask: boolean): void;
  remove(): Promise<void>;
  loadMore(): Promise<void>;
  name(clusterId: number, name: string | undefined): Promise<void>;
  toggleCluster(clusterId: number): void;
  merge(): Promise<void>;
  openCluster(clusterId: number | undefined): void;
  toggleFace(faceId: string): void;
  split(): Promise<void>;
  rejectSelectedFaces(): Promise<void>;
  rejectCluster(clusterId: number): Promise<void>;
  dispose(): void;
}

function toggled<T>(items: readonly T[], item: T): readonly T[] {
  return items.includes(item) ? items.filter((entry) => entry !== item) : [...items, item];
}

/** A failure as the person should read it; models that cannot be pinned get their own text. */
function failureText(error: unknown): string {
  const message = errorText(error);
  return /no pinned checksum/i.test(message)
    ? t('faces', 'notPinned')
    : t('faces', 'actionFailed', { message });
}

export function createFacesController(
  client: FacesClient,
  redraw: () => void,
  onStatus?: (status: FacesComponentStatus) => void,
): FacesController {
  let state = INITIAL_FACES_STATE;
  let disposed = false;

  function patch(change: Partial<FacesState>): void {
    if (disposed) return;
    state = { ...state, ...change };
    redraw();
  }

  async function guarded(busy: FacesBusy, work: () => Promise<void>): Promise<void> {
    patch({ busy, error: undefined, notice: undefined });
    try {
      await work();
    } catch (error: unknown) {
      patch({ error: failureText(error) });
    } finally {
      patch({ busy: undefined });
    }
  }

  function setStatus(status: FacesComponentStatus): void {
    patch({ status });
    onStatus?.(status);
  }

  async function loadClusters(limit: number): Promise<void> {
    const page = await client.listFaceClusters({ offset: 0, limit });
    const ids = new Set(page.clusters.map((cluster) => cluster.id));
    patch({
      clusters: page.clusters,
      clusterTotal: page.total,
      selectedClusters: state.selectedClusters.filter((id) => ids.has(id)),
      openClusterId:
        state.openClusterId !== undefined && ids.has(state.openClusterId)
          ? state.openClusterId
          : undefined,
      selectedFaces: [],
    });
  }

  /** Re-reads the clusters so the list always shows the backend's state after an edit. */
  async function reloadClusters(): Promise<void> {
    await loadClusters(Math.max(CLUSTER_PAGE_SIZE, state.clusters.length));
  }

  return {
    state: () => state,
    refresh: () =>
      guarded('loading', async () => {
        const status = await client.getFacesComponent();
        setStatus(status);
        if (facesReady(status)) await loadClusters(CLUSTER_PAGE_SIZE);
        else
          patch({ clusters: [], clusterTotal: 0, selectedClusters: [], openClusterId: undefined });
      }),
    choosePack: (pack) => patch({ pack, licenceAccepted: false }),
    setLicenceAccepted: (licenceAccepted) => patch({ licenceAccepted }),
    turnOn: () =>
      guarded('enable', async () => {
        const needsLicence =
          state.status?.packs.find((candidate) => candidate.id === state.pack)
            ?.requiresLicenceAcceptance === true;
        const enabled = await client.enableFaces({
          pack: state.pack,
          ...(needsLicence ? { acceptLicence: state.licenceAccepted } : {}),
        });
        setStatus(enabled);
        patch({ busy: 'install' });
        const installed = await client.installFaces();
        setStatus(installed);
        if (facesReady(installed)) await loadClusters(CLUSTER_PAGE_SIZE);
      }),
    askRemove: (confirmRemove) => patch({ confirmRemove }),
    remove: () =>
      guarded('remove', async () => {
        const result = await client.removeFacesComponent();
        patch({
          confirmRemove: false,
          clusters: [],
          clusterTotal: 0,
          selectedClusters: [],
          openClusterId: undefined,
          selectedFaces: [],
        });
        setStatus(await client.getFacesComponent());
        patch({ notice: t('faces', result.workerDataErased ? 'removed' : 'removedPending') });
      }),
    loadMore: () =>
      guarded('loading', async () => {
        const page = await client.listFaceClusters({
          offset: state.clusters.length,
          limit: CLUSTER_PAGE_SIZE,
        });
        patch({ clusters: [...state.clusters, ...page.clusters], clusterTotal: page.total });
      }),
    name: (clusterId, name) =>
      guarded('edit', async () => {
        const trimmed = name?.trim();
        await client.nameFaceCluster(clusterId, trimmed === '' ? undefined : trimmed);
        await reloadClusters();
      }),
    toggleCluster: (clusterId) =>
      patch({ selectedClusters: toggled(state.selectedClusters, clusterId) }),
    merge: () =>
      guarded('edit', async () => {
        const [target, ...sources] = state.selectedClusters;
        if (target === undefined || sources.length === 0) return;
        await client.mergeFaceClusters(target, sources);
        patch({ selectedClusters: [] });
        await reloadClusters();
      }),
    openCluster: (openClusterId) => patch({ openClusterId, selectedFaces: [] }),
    toggleFace: (faceId) => patch({ selectedFaces: toggled(state.selectedFaces, faceId) }),
    split: () =>
      guarded('edit', async () => {
        const clusterId = state.openClusterId;
        if (clusterId === undefined || state.selectedFaces.length === 0) return;
        await client.splitFaceCluster(clusterId, state.selectedFaces);
        await reloadClusters();
      }),
    rejectSelectedFaces: () =>
      guarded('edit', async () => {
        if (state.selectedFaces.length === 0) return;
        const result = await client.rejectFaces({ faceIds: state.selectedFaces });
        await reloadClusters();
        patch({ notice: t('faces', 'rejected', result.rejected) });
      }),
    rejectCluster: (clusterId) =>
      guarded('edit', async () => {
        const result = await client.rejectFaces({ clusterId });
        patch({ openClusterId: undefined });
        await reloadClusters();
        patch({ notice: t('faces', 'rejected', result.rejected) });
      }),
    dispose: () => {
      disposed = true;
    },
  };
}
