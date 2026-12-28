import type {
  EntrySummary,
  PhotoColorLabel,
  PhotoCulling,
  PhotoCullingChange,
  PhotoFlag,
} from '../../models';
import { isParentEntry } from '../panes/parent-entry';

/** Culling (task 0518): keys, values, RAW+JPEG pairs and quick filters. */

export type CullingCommand =
  | { readonly kind: 'rating'; readonly rating: number }
  | { readonly kind: 'flag'; readonly flag: PhotoFlag }
  | { readonly kind: 'label'; readonly label: Exclude<PhotoColorLabel, 'none'> };

export const COLOR_LABELS = ['red', 'yellow', 'green', 'blue'] as const;

const LABEL_KEYS: Readonly<Record<string, Exclude<PhotoColorLabel, 'none'>>> = {
  '6': 'red',
  '7': 'yellow',
  '8': 'green',
  '9': 'blue',
};
const FLAG_KEYS: Readonly<Record<string, PhotoFlag>> = { p: 'pick', x: 'reject', u: 'none' };

/** The command of an unmodified key press: 0–5 rate, P/X/U flag, 6–9 label. */
export function cullingCommandForKey(key: string): CullingCommand | undefined {
  if (/^[0-5]$/.test(key)) return { kind: 'rating', rating: Number(key) };
  const label = LABEL_KEYS[key];
  if (label !== undefined) return { kind: 'label', label };
  const flag = FLAG_KEYS[key.toLowerCase()];
  return flag === undefined ? undefined : { kind: 'flag', flag };
}

/** What `command` changes on photos holding `current`; a label every photo has is removed. */
export function changeFor(
  command: CullingCommand,
  current: readonly (PhotoCulling | undefined)[],
): PhotoCullingChange {
  switch (command.kind) {
    case 'rating':
      return { rating: command.rating };
    case 'flag':
      return { flag: command.flag };
    case 'label': {
      const all = current.length > 0 && current.every((value) => value?.label === command.label);
      return { label: all ? 'none' : command.label };
    }
  }
}

/** The values a photo shows once `change` is written; mirrors the backend's rules. */
export function applyCulling(current: PhotoCulling, change: PhotoCullingChange): PhotoCulling {
  const rejected = current.flag === 'reject';
  let { rating, flag } = current;
  if (change.rating !== undefined) {
    rating = change.rating;
    if (change.flag === undefined && rejected) flag = 'none';
  }
  if (change.flag !== undefined) {
    flag = change.flag;
    if (flag === 'reject') rating = 0;
  }
  return { location: current.location, rating, flag, label: change.label ?? current.label };
}

const RAW_EXTENSIONS: ReadonlySet<string> = new Set(
  '3fr arw cr2 cr3 crw dcr dng erf iiq kdc mrw nef nrw orf pef ptx raf rw2 rwl sr2 srf srw x3f'.split(
    ' ',
  ),
);
/** The developed file a pair is shown as, best first. */
const DEVELOPED_EXTENSIONS = ['jpg', 'jpeg', 'heic', 'heif', 'hif'];

export function isRawName(name: string): boolean {
  return RAW_EXTENSIONS.has(splitName(name).extension);
}

function splitName(name: string): { readonly stem: string; readonly extension: string } {
  const dot = name.lastIndexOf('.');
  return dot <= 0
    ? { stem: name.toLowerCase(), extension: '' }
    : { stem: name.slice(0, dot).toLowerCase(), extension: name.slice(dot + 1).toLowerCase() };
}

function folderAndStem(entry: EntrySummary): string {
  const uri = entry.location.uri;
  const folder = uri.slice(0, uri.lastIndexOf('/'));
  return `${entry.location.providerId}\0${folder}\0${splitName(entry.name).stem}`;
}

export interface PairGrouping {
  /** The entries without the RAW files that are shown with their developed file. */
  readonly entries: readonly EntrySummary[];
  /** The hidden RAW files, by the URI of the file that stands for them. */
  readonly partners: ReadonlyMap<string, readonly EntrySummary[]>;
}

/** Joins RAW files with the JPEG or HEIC of the same name in the same folder. */
export function groupRawJpegPairs(entries: readonly EntrySummary[]): PairGrouping {
  const developed = new Map<string, EntrySummary>();
  const rank = (entry: EntrySummary) =>
    DEVELOPED_EXTENSIONS.indexOf(splitName(entry.name).extension);
  const files = entries.filter((entry) => entry.kind === 'file' && !isParentEntry(entry.id));
  for (const entry of files) {
    if (rank(entry) < 0) continue;
    const key = folderAndStem(entry);
    const best = developed.get(key);
    if (best === undefined || rank(entry) < rank(best)) developed.set(key, entry);
  }
  const partners = new Map<string, EntrySummary[]>();
  const hidden = new Set<EntrySummary>();
  for (const entry of files) {
    if (!isRawName(entry.name)) continue;
    const primary = developed.get(folderAndStem(entry));
    if (primary === undefined) continue;
    const list = partners.get(primary.location.uri) ?? [];
    list.push(entry);
    partners.set(primary.location.uri, list);
    hidden.add(entry);
  }
  return {
    entries: hidden.size === 0 ? entries : entries.filter((entry) => !hidden.has(entry)),
    partners,
  };
}

export interface CullingFilter {
  /** Photos with at least this many stars; 0 is off. */
  readonly minRating: number;
  readonly flag: 'all' | 'picks' | 'rejects';
  readonly label: PhotoColorLabel;
}

export const NO_CULLING_FILTER: CullingFilter = { minRating: 0, flag: 'all', label: 'none' };

export function isFiltering(filter: CullingFilter): boolean {
  return filter.minRating > 0 || filter.flag !== 'all' || filter.label !== 'none';
}

/** Whether a photo passes; one whose values are not known yet does not. */
export function matchesFilter(culling: PhotoCulling | undefined, filter: CullingFilter): boolean {
  if (!isFiltering(filter)) return true;
  if (culling === undefined) return false;
  if (culling.rating < filter.minRating) return false;
  if (filter.flag === 'picks' && culling.flag !== 'pick') return false;
  if (filter.flag === 'rejects' && culling.flag !== 'reject') return false;
  return filter.label === 'none' || culling.label === filter.label;
}
