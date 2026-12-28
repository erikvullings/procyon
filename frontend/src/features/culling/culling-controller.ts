import type {
  EntrySummary,
  Location,
  Operation,
  OperationId,
  PhotoCulling,
  PhotoCullingChange,
  StartOperationRequest,
} from '../../models';
import { summaryKey } from '../directory-table/image-summary-loader';
import { isPhotoEntry } from '../directory-table/photos-layout';
import {
  applyCulling,
  type CullingCommand,
  type CullingFilter,
  changeFor,
  groupRawJpegPairs,
  isFiltering,
  matchesFilter,
  NO_CULLING_FILTER,
  type PairGrouping,
} from './culling-model';

/** Most photos one read asks for; the backend's own limit. */
const READ_BATCH = 200;
/** A lost completion event must not hold up later writes forever. */
const SETTLE_TIMEOUT_MS = 15_000;

export interface CullingDeps {
  readonly read: (locations: readonly Location[]) => Promise<readonly PhotoCulling[]>;
  readonly start: (request: StartOperationRequest) => Promise<Operation>;
  readonly redraw: () => void;
  readonly onError: (error: unknown) => void;
}

/** How a tab's entries are presented. */
export interface CullingPresentation {
  /** Show RAW+JPEG pairs as one entry. */
  readonly pairs: boolean;
  /** Apply the tab's quick filter. */
  readonly filter: boolean;
}

export interface CullingController {
  /** The stored values, or `undefined` while they are being read. */
  cullingFor(entry: EntrySummary): PhotoCulling | undefined;
  /** The entries a tab shows: pairs joined and the culling filter applied. */
  present(
    tabKey: string,
    entries: readonly EntrySummary[],
    how: CullingPresentation,
  ): readonly EntrySummary[];
  /** The RAW files a tab shows as part of `entry`. */
  partnersOf(tabKey: string, entry: EntrySummary): readonly EntrySummary[];
  /** `entries` followed by the RAW files the tab shows as part of them. */
  withPartnerEntries(tabKey: string, entries: readonly EntrySummary[]): readonly EntrySummary[];
  /** `locations` followed by those of the RAW files the tab shows as part of them. */
  withPartnerLocations(tabKey: string, locations: readonly Location[]): readonly Location[];
  filterFor(tabKey: string): CullingFilter;
  setFilter(tabKey: string, filter: CullingFilter): void;
  /** Writes `command` to the photos among `entries` and their pair partners. */
  apply(tabKey: string, entries: readonly EntrySummary[], command: CullingCommand): Promise<void>;
  /** What `apply` would change. */
  changeOf(entries: readonly EntrySummary[], command: CullingCommand): PhotoCullingChange;
  /** The rejected photos of a folder listing, with their pair partners. */
  rejectsOf(entries: readonly EntrySummary[]): Promise<readonly EntrySummary[]>;
  /** A finished operation: culling and undo change what is stored. */
  operationSettled(operation: Operation): void;
}

interface Stored {
  value?: PhotoCulling;
  /** Changes when the photo or one of its sidecars does. */
  signature: string;
  stale: boolean;
  /** Writes under way; reads are ignored until they finish. */
  writing: number;
  generation: number;
}

interface Presented {
  readonly input: readonly EntrySummary[];
  readonly key: string;
  readonly entries: readonly EntrySummary[];
}

export function createCullingController(deps: CullingDeps): CullingController {
  const stored = new Map<string, Stored>();
  const partners = new Map<string, PairGrouping['partners']>();
  const filters = new Map<string, CullingFilter>();
  const presented = new Map<string, Presented>();
  const groupings = new WeakMap<readonly EntrySummary[], PairGrouping>();
  const signed = new WeakSet<readonly EntrySummary[]>();
  const queue = new Map<string, Location>();
  const waiting = new Map<OperationId, () => void>();
  const settled = new Set<OperationId>();
  let idle: (() => void)[] = [];
  let reading = false;
  let writes: Promise<void> = Promise.resolve();
  let version = 0;

  function changed(): void {
    version += 1;
    deps.redraw();
  }

  function record(entry: EntrySummary): Stored {
    const uri = entry.location.uri;
    let found = stored.get(uri);
    if (found === undefined) {
      found = { signature: summaryKey(entry), stale: true, writing: 0, generation: 0 };
      stored.set(uri, found);
    }
    return found;
  }

  function request(entry: EntrySummary): void {
    const state = record(entry);
    if (!state.stale || state.writing > 0) return;
    state.stale = false;
    queue.set(entry.location.uri, entry.location);
    void drain();
  }

  async function drain(): Promise<void> {
    if (reading) return;
    reading = true;
    // Let one render pass collect its photos into one batch.
    await Promise.resolve();
    while (queue.size > 0) {
      const batch = [...queue].slice(0, READ_BATCH);
      const generations = batch.map(([uri]) => stored.get(uri)?.generation);
      for (const [uri] of batch) queue.delete(uri);
      try {
        const values = await deps.read(batch.map(([, location]) => location));
        batch.forEach(([uri], index) => {
          const state = stored.get(uri);
          const value = values.find((candidate) => candidate.location.uri === uri);
          if (state === undefined || value === undefined) return;
          if (state.writing === 0 && state.generation === generations[index]) state.value = value;
        });
        changed();
      } catch (error: unknown) {
        deps.onError(error);
      }
    }
    reading = false;
    for (const resolve of idle) resolve();
    idle = [];
  }

  function whenRead(): Promise<void> {
    if (!reading && queue.size === 0) return Promise.resolve();
    return new Promise((resolve) => idle.push(resolve));
  }

  /** Marks photos whose files or sidecars changed since they were read. */
  function compareSignatures(entries: readonly EntrySummary[]): void {
    if (signed.has(entries)) return;
    signed.add(entries);
    const sidecars = new Map<string, string>();
    for (const entry of entries) {
      if (entry.name.toLowerCase().endsWith('.xmp')) {
        sidecars.set(entry.location.uri.toLowerCase(), summaryKey(entry));
      }
    }
    for (const entry of entries) {
      if (!isPhotoEntry(entry)) continue;
      const uri = entry.location.uri.toLowerCase();
      const signature = [
        summaryKey(entry),
        sidecars.get(`${uri}.xmp`),
        sidecars.get(`${uri.replace(/\.[^./]*$/, '')}.xmp`),
      ].join(' ');
      const state = record(entry);
      if (state.signature !== signature) {
        state.signature = signature;
        state.stale = true;
      }
    }
  }

  function groupingOf(entries: readonly EntrySummary[]): PairGrouping {
    let grouping = groupings.get(entries);
    if (grouping === undefined) {
      grouping = groupRawJpegPairs(entries);
      groupings.set(entries, grouping);
    }
    return grouping;
  }

  function cullingFor(entry: EntrySummary): PhotoCulling | undefined {
    request(entry);
    return stored.get(entry.location.uri)?.value;
  }

  function partnersOf(tabKey: string, entry: EntrySummary): readonly EntrySummary[] {
    return partners.get(tabKey)?.get(entry.location.uri) ?? [];
  }

  function withPartners(tabKey: string, entries: readonly EntrySummary[]): readonly EntrySummary[] {
    const all = new Map<string, EntrySummary>();
    for (const entry of entries) all.set(entry.location.uri, entry);
    for (const entry of entries) {
      for (const partner of partnersOf(tabKey, entry)) all.set(partner.location.uri, partner);
    }
    return all.size === entries.length ? entries : [...all.values()];
  }

  function changeOf(entries: readonly EntrySummary[], command: CullingCommand): PhotoCullingChange {
    return changeFor(
      command,
      entries.filter(isPhotoEntry).map((entry) => stored.get(entry.location.uri)?.value),
    );
  }

  function settle(operationId: OperationId): Promise<void> {
    if (settled.delete(operationId)) return Promise.resolve();
    return new Promise((resolve) => {
      const done = () => {
        clearTimeout(timer);
        waiting.delete(operationId);
        resolve();
      };
      const timer = setTimeout(done, SETTLE_TIMEOUT_MS);
      waiting.set(operationId, done);
    });
  }

  async function write(
    targets: readonly EntrySummary[],
    change: PhotoCullingChange,
  ): Promise<void> {
    try {
      const operation = await deps.start({
        type: 'cullPhotos',
        sources: targets.map((entry) => entry.location),
        conflictPolicy: 'ask',
        photoCulling: change,
      });
      if (operation.state !== 'completed') await settle(operation.id);
    } catch (error: unknown) {
      deps.onError(error);
    } finally {
      for (const entry of targets) {
        const state = record(entry);
        state.writing -= 1;
        state.stale = true;
      }
      // Read back what was really stored; a refused photo shows its old values again.
      for (const entry of targets) request(entry);
    }
  }

  return {
    cullingFor,
    partnersOf,
    changeOf,
    withPartnerEntries: withPartners,

    withPartnerLocations(tabKey, locations) {
      const known = partners.get(tabKey);
      if (known === undefined) return locations;
      const all = new Map(locations.map((location) => [location.uri, location]));
      for (const location of locations) {
        for (const partner of known.get(location.uri) ?? []) {
          all.set(partner.location.uri, partner.location);
        }
      }
      return all.size === locations.length ? locations : [...all.values()];
    },

    present(tabKey, entries, how) {
      compareSignatures(entries);
      // Kept outside the cache check, so switching a tab back to a list forgets its pairs.
      if (how.pairs) partners.set(tabKey, groupingOf(entries).partners);
      else partners.delete(tabKey);
      const filter = how.filter ? (filters.get(tabKey) ?? NO_CULLING_FILTER) : NO_CULLING_FILTER;
      const filtering = isFiltering(filter);
      const key = `${how.pairs}|${JSON.stringify(filter)}|${filtering ? version : ''}`;
      const cached = presented.get(tabKey);
      if (cached?.input === entries && cached.key === key) return cached.entries;
      let shown = entries;
      if (how.pairs) shown = groupingOf(entries).entries;
      if (filtering) {
        shown = shown.filter(
          (entry) => !isPhotoEntry(entry) || matchesFilter(cullingFor(entry), filter),
        );
      }
      presented.set(tabKey, { input: entries, key, entries: shown });
      return shown;
    },

    filterFor: (tabKey) => filters.get(tabKey) ?? NO_CULLING_FILTER,

    setFilter(tabKey, filter) {
      filters.set(tabKey, filter);
      changed();
    },

    apply(tabKey, entries, command) {
      const primaries = entries.filter(isPhotoEntry);
      if (primaries.length === 0) return writes;
      const change = changeOf(primaries, command);
      const targets = withPartners(tabKey, primaries);
      for (const entry of targets) {
        const state = record(entry);
        state.writing += 1;
        state.generation += 1;
        state.value = applyCulling(
          state.value ?? { location: entry.location, rating: 0, flag: 'none', label: 'none' },
          change,
        );
      }
      changed();
      writes = writes.then(() => write(targets, change));
      return writes;
    },

    async rejectsOf(entries) {
      await writes;
      const photos = entries.filter(isPhotoEntry);
      compareSignatures(entries);
      for (const entry of photos) request(entry);
      await whenRead();
      const grouping = groupingOf(entries);
      const rejected = grouping.entries.filter(
        (entry) => isPhotoEntry(entry) && stored.get(entry.location.uri)?.value?.flag === 'reject',
      );
      return rejected.flatMap((entry) => [
        entry,
        ...(grouping.partners.get(entry.location.uri) ?? []),
      ]);
    },

    operationSettled(operation) {
      if (operation.kind !== 'cullPhotos' && operation.kind !== 'undo') return;
      const resolve = waiting.get(operation.id);
      if (resolve !== undefined) resolve();
      else if (operation.kind === 'cullPhotos') settled.add(operation.id);
      if (operation.kind === 'undo') {
        for (const state of stored.values()) state.stale = true;
        changed();
      }
    },
  };
}
