import { splitValues } from './knowledge-scope';

/** The picker values before they are converted to the worker's typed facet filters. */
export interface FacetFilterDraft {
  readonly fromDate: string;
  readonly toDate: string;
  readonly includeSources: string;
  readonly excludeSources: string;
  readonly numericKey: string;
  readonly minimum: string;
  readonly maximum: string;
}

export const EMPTY_FACET_FILTER_DRAFT: FacetFilterDraft = {
  fromDate: '',
  toDate: '',
  includeSources: '',
  excludeSources: '',
  numericKey: '',
  minimum: '',
  maximum: '',
};

/** JSON-friendly values used by the worker's facet-filter DTO. */
export type FacetFilterValue =
  | number
  | string[]
  | { readonly min?: number; readonly max?: number }
  | { readonly include: string[]; readonly exclude: string[] };

/** One typed predicate over a persisted record facet. */
export interface FacetFilter {
  readonly key: string;
  readonly op: 'in' | 'range';
  readonly value: FacetFilterValue;
}

export type FacetFilterError =
  | 'invalidDate'
  | 'dateOrder'
  | 'numericKeyRequired'
  | 'invalidNumber'
  | 'numericOrder';

export type FacetFilterResult =
  | { readonly ok: true; readonly filters: FacetFilter[] }
  | { readonly ok: false; readonly error: FacetFilterError };

function sourceValues(value: string): string[] {
  return [
    ...new Set(
      value
        .split(/\n/u)
        .flatMap((line) => splitValues(line))
        .map((item) => item.trim())
        .filter(Boolean),
    ),
  ];
}

function dateValue(value: string, endOfDay: boolean): number | undefined {
  if (value.length === 0) return undefined;
  if (!/^\d{4}-\d{2}-\d{2}$/u.test(value)) return Number.NaN;
  const time = endOfDay ? 'T23:59:59.999Z' : 'T00:00:00.000Z';
  const parsed = Date.parse(`${value}${time}`);
  if (!Number.isFinite(parsed) || new Date(parsed).toISOString().slice(0, 10) !== value) {
    return Number.NaN;
  }
  return parsed;
}

function numberValue(value: string): number | undefined {
  if (value.trim().length === 0) return undefined;
  const parsed = Number(value);
  return Number.isFinite(parsed) ? parsed : Number.NaN;
}

/** Converts and validates the draft without sending facet text into an embedding request. */
export function facetFiltersFromDraft(draft: FacetFilterDraft): FacetFilterResult {
  const from = dateValue(draft.fromDate, false);
  const to = dateValue(draft.toDate, true);
  if (Number.isNaN(from) || Number.isNaN(to)) return { ok: false, error: 'invalidDate' };
  if (from !== undefined && to !== undefined && from > to) {
    return { ok: false, error: 'dateOrder' };
  }

  const minimum = numberValue(draft.minimum);
  const maximum = numberValue(draft.maximum);
  if (Number.isNaN(minimum) || Number.isNaN(maximum)) {
    return { ok: false, error: 'invalidNumber' };
  }
  const numericKey = draft.numericKey.trim();
  if (numericKey.length === 0 && (minimum !== undefined || maximum !== undefined)) {
    return { ok: false, error: 'numericKeyRequired' };
  }
  if (minimum !== undefined && maximum !== undefined && minimum > maximum) {
    return { ok: false, error: 'numericOrder' };
  }

  const filters: FacetFilter[] = [];
  if (from !== undefined || to !== undefined) {
    filters.push({
      key: 'published_at',
      op: 'range',
      value: {
        ...(from === undefined ? {} : { min: from }),
        ...(to === undefined ? {} : { max: to }),
      },
    });
  }
  const included = sourceValues(draft.includeSources);
  const excluded = sourceValues(draft.excludeSources);
  if (included.length > 0 || excluded.length > 0) {
    filters.push({
      key: 'source',
      op: 'in',
      value: { include: included, exclude: excluded },
    });
  }
  if (numericKey.length > 0 && (minimum !== undefined || maximum !== undefined)) {
    filters.push({
      key: numericKey,
      op: 'range',
      value: {
        ...(minimum === undefined ? {} : { min: minimum }),
        ...(maximum === undefined ? {} : { max: maximum }),
      },
    });
  }
  return { ok: true, filters };
}

/** Keeps the existing request DTO fields and adds the optional facet array at the transport edge. */
export function withFacetFilters<T extends object>(
  request: T,
  filters: readonly FacetFilter[],
): T | (T & { facets: FacetFilter[] }) {
  return filters.length === 0 ? request : { ...request, facets: [...filters] };
}
