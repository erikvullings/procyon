import { getLocale } from '../../i18n';
import type { EntrySummary } from '../../models/entry';
import { extensionGroupKey, hubParentFolderName } from '../directory-table/extension-groups';

export type SortColumn = 'name' | 'extension' | 'size' | 'modified';
export type SortDirection = 'ascending' | 'descending';

export interface EntrySort {
  column: SortColumn;
  direction: SortDirection;
}

/** The frontend currently supports no sort or one sort key; the tuple leaves room for expansion. */
export type SortModel = readonly [] | readonly [EntrySort];

export interface ResponsiveSortOptions {
  readonly frameBudgetMs?: number;
  readonly yieldToMain?: () => Promise<void>;
  readonly groupByParentPath?: boolean;
  /** Keeps files with the same extension together (the document hub, task 0357); wins over
   * `groupByParentPath`. */
  readonly groupByExtension?: boolean;
}

interface IndexedEntry {
  readonly entry: EntrySummary;
  readonly index: number;
}

/** Name comparison for one locale: natural number order, accents and case ignored first, then a
 * stable tie-break so equal-looking names keep a fixed order (task 0529). */
export function createNameComparer(locale: string): (left: string, right: string) => number {
  const natural = new Intl.Collator(locale, { numeric: true, sensitivity: 'base' });
  const deterministic = new Intl.Collator(locale, {
    numeric: true,
    sensitivity: 'variant',
    caseFirst: 'lower',
  });
  return (left, right) => natural.compare(left, right) || deterministic.compare(left, right);
}

const nameComparers = new Map<string, (left: string, right: string) => number>();

let binaryNames = false;
/** A language chosen for sorting, whatever the interface language is. */
let sortingLocale: string | undefined;

/** Languages offered for sorting names (those whose alphabets differ most from English). */
export const NAME_SORTING_LOCALES = [
  'cs',
  'da',
  'de',
  'el',
  'es',
  'fi',
  'fr',
  'hu',
  'it',
  'ja',
  'ko',
  'nb',
  'nl',
  'pl',
  'pt',
  'ru',
  'sk',
  'sv',
  'tr',
  'uk',
  'zh',
] as const;

/** Whether the browser knows the language tag. */
function isKnownLocale(locale: string): boolean {
  try {
    return Intl.getCanonicalLocales(locale).length > 0;
  } catch {
    return false;
  }
}

/**
 * Chooses how names are ordered: by the interface language, by code point, or by a chosen
 * language (task 0529). An unknown or empty language falls back to the interface language.
 */
export function setNameSorting(
  sorting: 'interface' | 'binary' | 'locale' | undefined,
  locale?: string,
): void {
  binaryNames = sorting === 'binary';
  sortingLocale =
    sorting === 'locale' && locale !== undefined && isKnownLocale(locale) ? locale : undefined;
}

function compareBinary(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}

/** Names sort by the language of the interface: Polish puts `ł` after `l`, German `ä` with `a`. */
function compareNames(left: string, right: string): number {
  if (binaryNames) return compareBinary(left, right);
  const locale = sortingLocale ?? getLocale();
  let comparer = nameComparers.get(locale);
  if (comparer === undefined) {
    comparer = createNameComparer(locale);
    nameComparers.set(locale, comparer);
  }
  return comparer(left, right);
}

function compareRaw<T extends number | string>(left: T | undefined, right: T | undefined): number {
  if (left === right) return 0;
  if (left === undefined) return -1;
  if (right === undefined) return 1;
  return left < right ? -1 : 1;
}

function parentPath(entry: EntrySummary): string {
  try {
    const path = decodeURIComponent(new URL(entry.location.uri).pathname).replace(/\/+$/u, '');
    const separator = path.lastIndexOf('/');
    return `${entry.location.providerId}:${new URL(entry.location.uri).host}${separator <= 0 ? '/' : path.slice(0, separator)}`;
  } catch {
    return entry.location.uri;
  }
}

function compareByColumn(left: EntrySummary, right: EntrySummary, column: SortColumn): number {
  switch (column) {
    case 'name':
      return compareNames(left.name, right.name);
    case 'extension':
      return compareRaw(left.extension, right.extension);
    case 'size':
      return compareRaw(left.size, right.size);
    case 'modified': {
      const comparison = compareRaw(left.modifiedAt, right.modifiedAt);
      // Archive entries often share the same second-level timestamp; tie-break by name to keep
      // descending/ascending modified sort deterministic and intuitive.
      return comparison !== 0 ? comparison : compareNames(left.name, right.name);
    }
  }
}

/** Returns a sorted copy and preserves input order whenever the configured keys compare equally. */
export function sortEntries(
  entries: readonly EntrySummary[],
  sort: SortModel,
  foldersFirst: boolean,
  options: Pick<ResponsiveSortOptions, 'groupByParentPath' | 'groupByExtension'> = {},
): EntrySummary[] {
  const descriptor = sort[0];
  return entries
    .map((entry, index) => ({ entry, index }))
    .sort((left, right) => {
      const groupComparison = compareGroups(left.entry, right.entry, descriptor, options);
      if (groupComparison !== 0) return groupComparison;
      if (foldersFirst && left.entry.kind !== right.entry.kind) {
        if (left.entry.kind === 'directory') return -1;
        if (right.entry.kind === 'directory') return 1;
      }

      if (descriptor !== undefined) {
        const comparison = compareByColumn(left.entry, right.entry, descriptor.column);
        if (comparison !== 0) {
          return descriptor.direction === 'ascending' ? comparison : -comparison;
        }
      }
      return left.index - right.index;
    })
    .map(({ entry }) => entry);
}

/** Orders two entries by their group (extension, else parent folder) before any column sort, so
 * each group stays contiguous. Name sorting within an extension orders by the displayed folder
 * first. Descending name sorts reverse the group order as well. */
function compareGroups(
  left: EntrySummary,
  right: EntrySummary,
  descriptor: EntrySort | undefined,
  grouping: Pick<ResponsiveSortOptions, 'groupByParentPath' | 'groupByExtension'>,
): number {
  let comparison = 0;
  if (grouping.groupByExtension === true) {
    const leftKey = extensionGroupKey(left);
    const rightKey = extensionGroupKey(right);
    comparison =
      leftKey === '' || rightKey === ''
        ? Number(leftKey === '') - Number(rightKey === '')
        : compareNames(leftKey, rightKey);
    if (comparison === 0 && descriptor?.column === 'name') {
      comparison = compareNames(hubParentFolderName(left), hubParentFolderName(right));
    }
  } else if (grouping.groupByParentPath === true) {
    comparison = compareNames(parentPath(left), parentPath(right));
  }
  return comparison !== 0 && descriptor?.column === 'name' && descriptor.direction === 'descending'
    ? -comparison
    : comparison;
}

function compareIndexed(
  left: IndexedEntry,
  right: IndexedEntry,
  descriptor: EntrySort | undefined,
  foldersFirst: boolean,
  grouping: Pick<ResponsiveSortOptions, 'groupByParentPath' | 'groupByExtension'>,
): number {
  const groupComparison = compareGroups(left.entry, right.entry, descriptor, grouping);
  if (groupComparison !== 0) return groupComparison;
  if (foldersFirst && left.entry.kind !== right.entry.kind) {
    if (left.entry.kind === 'directory') return -1;
    if (right.entry.kind === 'directory') return 1;
  }
  if (descriptor !== undefined) {
    const comparison = compareByColumn(left.entry, right.entry, descriptor.column);
    if (comparison !== 0) {
      return descriptor.direction === 'ascending' ? comparison : -comparison;
    }
  }
  return left.index - right.index;
}

function defaultYieldToMain(): Promise<void> {
  return new Promise((resolve) => {
    if (typeof requestAnimationFrame === 'function') {
      requestAnimationFrame(() => resolve());
    } else {
      setTimeout(resolve, 0);
    }
  });
}

/**
 * Stable cooperative merge sort. Work yields within the configured frame budget,
 * so sorting a large loaded page does not monopolize the browser main thread.
 */
export async function sortEntriesResponsive(
  entries: readonly EntrySummary[],
  sort: SortModel,
  foldersFirst: boolean,
  options: ResponsiveSortOptions = {},
): Promise<EntrySummary[]> {
  const frameBudgetMs = options.frameBudgetMs ?? 8;
  const yieldToMain = options.yieldToMain ?? defaultYieldToMain;
  let sliceStartedAt = performance.now();

  async function checkpoint(): Promise<void> {
    if (performance.now() - sliceStartedAt < frameBudgetMs) {
      return;
    }
    await yieldToMain();
    sliceStartedAt = performance.now();
  }

  let source = new Array<IndexedEntry>(entries.length);
  for (let index = 0; index < entries.length; index += 1) {
    const entry = entries[index];
    if (entry !== undefined) {
      source[index] = { entry, index };
    }
    if ((index & 511) === 0) await checkpoint();
  }

  let target = new Array<IndexedEntry>(entries.length);
  const descriptor = sort[0];
  for (let width = 1; width < entries.length; width *= 2) {
    for (let start = 0; start < entries.length; start += width * 2) {
      const middle = Math.min(start + width, entries.length);
      const end = Math.min(start + width * 2, entries.length);
      let left = start;
      let right = middle;
      for (let output = start; output < end; output += 1) {
        const takeLeft =
          right >= end ||
          (left < middle &&
            compareIndexed(
              source[left] as IndexedEntry,
              source[right] as IndexedEntry,
              descriptor,
              foldersFirst,
              options,
            ) <= 0);
        target[output] = source[takeLeft ? left++ : right++] as IndexedEntry;
        if ((output & 511) === 0) await checkpoint();
      }
    }
    [source, target] = [target, source];
    await checkpoint();
  }

  const result = new Array<EntrySummary>(entries.length);
  for (let index = 0; index < source.length; index += 1) {
    result[index] = (source[index] as IndexedEntry).entry;
    if ((index & 511) === 0) await checkpoint();
  }
  return result;
}
