import { errorText } from '../../i18n';
import type {
  Location,
  PhotoSource,
  PhotoSourceEntry,
  PhotoSourceFilter,
  PhotoSourcePage,
  PhotoSourceSelection,
} from '../../models';

/** The slice of the photo client the "photos by source" view needs. */
export interface PhotoSourceClient {
  listPhotosBySource(
    filter: PhotoSourceFilter,
    options?: { offset?: number; limit?: number },
  ): Promise<PhotoSourcePage>;
  selectPhotosBySource(filter: PhotoSourceFilter): Promise<PhotoSourceSelection>;
  markPhotosMine(locations: readonly Location[], mine: boolean): Promise<number>;
}

/** Every source, in the order the chips are shown. */
export const PHOTO_SOURCES: readonly PhotoSource[] = [
  'messaging',
  'screenshot',
  'camera',
  'editedExported',
  'unknown',
];

export const SOURCE_PAGE_SIZE = 100;

interface SelectedPhoto {
  readonly location: Location;
  readonly sizeBytes: number | undefined;
}

/** What the view shows; the controller replaces it wholesale on every change. */
export interface PhotoSourceViewState {
  readonly sources: readonly PhotoSource[];
  readonly folder: Location | undefined;
  readonly recursive: boolean;
  /** `YYYY-MM-DD` as typed in a date input; empty means unbounded. */
  readonly fromDate: string;
  readonly toDate: string;
  readonly includeMine: boolean;
  readonly entries: readonly PhotoSourceEntry[];
  readonly totalCount: number;
  readonly totalSizeBytes: number;
  readonly hasMore: boolean;
  readonly loaded: boolean;
  readonly busy: boolean;
  readonly error: string | undefined;
  readonly selected: ReadonlyMap<string, SelectedPhoto>;
  /** Size of the last "select all" (it covers photos that are not loaded); cleared by a toggle. */
  readonly bulkBytes: number | undefined;
  /** The last bulk selection hit the backend's bound. */
  readonly truncated: boolean;
  /** Photos just marked "this is mine", for undo. */
  readonly lastMarked: readonly Location[];
}

export interface PhotoSourceControllerOptions {
  readonly client: PhotoSourceClient;
  readonly folder?: Location | undefined;
  /** Hands exact locations to the normal confirmed recycle-bin delete flow. */
  readonly onDelete?: ((locations: readonly Location[]) => Promise<unknown>) | undefined;
  readonly redraw: () => void;
}

function startOfDay(date: string): number | undefined {
  if (date === '') return undefined;
  const parsed = new Date(`${date}T00:00:00`).getTime();
  return Number.isNaN(parsed) ? undefined : parsed;
}

function dayAfter(date: string): number | undefined {
  const start = startOfDay(date);
  if (start === undefined) return undefined;
  const next = new Date(start);
  next.setDate(next.getDate() + 1);
  return next.getTime();
}

/** The wire filter for the chosen chips, folder and dates. */
export function toSourceFilter(
  state: Pick<
    PhotoSourceViewState,
    'sources' | 'folder' | 'recursive' | 'fromDate' | 'toDate' | 'includeMine'
  >,
  sources: readonly PhotoSource[] = state.sources,
): PhotoSourceFilter {
  const fromMs = startOfDay(state.fromDate);
  const toMs = dayAfter(state.toDate);
  return {
    sources,
    ...(state.folder === undefined ? {} : { folder: state.folder, recursive: state.recursive }),
    ...(fromMs === undefined ? {} : { fromMs }),
    ...(toMs === undefined ? {} : { toMs }),
    includeMine: state.includeMine,
  };
}

/** Selected photos' bytes: the bulk figure, or the sizes of the photos picked one by one. */
export function selectedBytes(state: PhotoSourceViewState): number {
  if (state.bulkBytes !== undefined) return state.bulkBytes;
  let total = 0;
  for (const photo of state.selected.values()) total += photo.sizeBytes ?? 0;
  return total;
}

export interface PhotoSourceController {
  state(): PhotoSourceViewState;
  toggleSource(source: PhotoSource): void;
  setFolder(folder: Location | undefined): void;
  setRecursive(recursive: boolean): void;
  setDates(fromDate: string, toDate: string): void;
  setIncludeMine(includeMine: boolean): void;
  search(): Promise<void>;
  loadMore(): Promise<void>;
  toggle(entry: PhotoSourceEntry): void;
  selectAllMessaging(): Promise<void>;
  selectAllMatching(): Promise<void>;
  clearSelection(): void;
  deleteSelected(): Promise<void>;
  markSelected(mine: boolean): Promise<void>;
  undoMarked(): Promise<void>;
  dispose(): void;
}

export function createPhotoSourceController(
  options: PhotoSourceControllerOptions,
): PhotoSourceController {
  let state: PhotoSourceViewState = {
    sources: ['messaging', 'screenshot'],
    folder: options.folder,
    recursive: true,
    fromDate: '',
    toDate: '',
    includeMine: false,
    entries: [],
    totalCount: 0,
    totalSizeBytes: 0,
    hasMore: false,
    loaded: false,
    busy: false,
    error: undefined,
    selected: new Map(),
    bulkBytes: undefined,
    truncated: false,
    lastMarked: [],
  };
  let generation = 0;

  function update(patch: Partial<PhotoSourceViewState>): void {
    state = { ...state, ...patch };
    options.redraw();
  }

  async function guarded<T>(work: () => Promise<T>): Promise<T | undefined> {
    generation += 1;
    const token = generation;
    update({ busy: true, error: undefined });
    try {
      const result = await work();
      return token === generation ? result : undefined;
    } catch (cause: unknown) {
      if (token === generation) update({ error: errorText(cause) });
      return undefined;
    } finally {
      if (token === generation) update({ busy: false });
    }
  }

  async function search(): Promise<void> {
    const page = await guarded(() =>
      options.client.listPhotosBySource(toSourceFilter(state), {
        offset: 0,
        limit: SOURCE_PAGE_SIZE,
      }),
    );
    if (page === undefined) return;
    update({
      entries: page.entries,
      totalCount: page.totalCount,
      totalSizeBytes: page.totalSizeBytes,
      hasMore: page.hasMore,
      loaded: true,
    });
  }

  async function loadMore(): Promise<void> {
    if (state.busy || !state.hasMore) return;
    const offset = state.entries.length;
    const page = await guarded(() =>
      options.client.listPhotosBySource(toSourceFilter(state), {
        offset,
        limit: SOURCE_PAGE_SIZE,
      }),
    );
    if (page === undefined) return;
    update({
      entries: [...state.entries, ...page.entries],
      totalCount: page.totalCount,
      totalSizeBytes: page.totalSizeBytes,
      hasMore: page.hasMore,
    });
  }

  async function selectAll(sources: readonly PhotoSource[]): Promise<void> {
    const selection = await guarded(() =>
      options.client.selectPhotosBySource(toSourceFilter(state, sources)),
    );
    if (selection === undefined) return;
    update({
      selected: new Map(
        selection.locations.map((location) => [
          location.uri,
          { location, sizeBytes: undefined } satisfies SelectedPhoto,
        ]),
      ),
      bulkBytes: selection.totalSizeBytes,
      truncated: selection.truncated,
    });
  }

  const clearedSelection = {
    selected: new Map<string, SelectedPhoto>(),
    bulkBytes: undefined,
    truncated: false,
  } as const;

  function selectedLocations(): Location[] {
    return [...state.selected.values()].map((photo) => photo.location);
  }

  async function mark(locations: readonly Location[], mine: boolean): Promise<boolean> {
    if (locations.length === 0) return false;
    const changed = await guarded(() => options.client.markPhotosMine(locations, mine));
    return changed !== undefined;
  }

  return {
    state: () => state,
    toggleSource: (source) =>
      update({
        sources: state.sources.includes(source)
          ? state.sources.filter((candidate) => candidate !== source)
          : PHOTO_SOURCES.filter(
              (candidate) => candidate === source || state.sources.includes(candidate),
            ),
      }),
    setFolder: (folder) => update({ folder }),
    setRecursive: (recursive) => update({ recursive }),
    setDates: (fromDate, toDate) => update({ fromDate, toDate }),
    setIncludeMine: (includeMine) => update({ includeMine }),
    search,
    loadMore,
    toggle: (entry) => {
      const selected = new Map(state.selected);
      if (selected.has(entry.location.uri)) selected.delete(entry.location.uri);
      else {
        selected.set(entry.location.uri, {
          location: entry.location,
          sizeBytes: entry.sizeBytes ?? undefined,
        });
      }
      // A single toggle drops the bulk figure; sizes are then summed from what was picked.
      const known = new Map(
        [...selected].map(([uri, photo]) => {
          const loaded = state.entries.find((candidate) => candidate.location.uri === uri);
          return [uri, { ...photo, sizeBytes: photo.sizeBytes ?? loaded?.sizeBytes ?? undefined }];
        }),
      );
      update({ selected: known, bulkBytes: undefined, truncated: false });
    },
    selectAllMessaging: () => selectAll(['messaging']),
    selectAllMatching: () => selectAll(state.sources),
    clearSelection: () => update(clearedSelection),
    deleteSelected: async () => {
      const locations = selectedLocations();
      if (locations.length === 0 || options.onDelete === undefined) return;
      try {
        await options.onDelete(locations);
      } catch (cause: unknown) {
        update({ error: errorText(cause) });
        return;
      }
      update(clearedSelection);
      await search();
    },
    markSelected: async (mine) => {
      const locations = selectedLocations();
      if (!(await mark(locations, mine))) return;
      update({ ...clearedSelection, lastMarked: mine ? locations : [] });
      await search();
    },
    undoMarked: async () => {
      const locations = state.lastMarked;
      if (!(await mark(locations, false))) return;
      update({ lastMarked: [] });
      await search();
    },
    dispose: () => {
      generation += 1;
    },
  };
}
