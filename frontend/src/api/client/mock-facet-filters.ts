import type { FacetFilterDto } from '../generated/models';
import { MockClientError } from './mock-shared';

export type MockFacetScalar = string | number;
export type MockFacetValues = Readonly<Record<string, readonly MockFacetScalar[]>>;

/** Combines document facets with a chunk's overrides without mutating either fixture. */
export function mockFacetValues(
  ...layers: readonly (MockFacetValues | undefined)[]
): MockFacetValues {
  const merged = Object.create(null) as Record<string, MockFacetScalar[]>;
  for (const layer of layers) {
    for (const [key, values] of Object.entries(layer ?? {})) {
      merged[key] = [...values];
    }
  }
  return merged;
}

function scalar(value: unknown): MockFacetScalar | undefined {
  return typeof value === 'string' || typeof value === 'number' ? value : undefined;
}

function scalarList(value: unknown): readonly MockFacetScalar[] | undefined {
  if (!Array.isArray(value)) return undefined;
  const result: MockFacetScalar[] = [];
  for (const item of value) {
    const parsed = scalar(item);
    if (parsed === undefined) return undefined;
    result.push(parsed);
  }
  return result;
}

const INTEGER_TEXT = /^[+-]?\d+$/u;
const DECIMAL_TEXT = /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/u;
const DATE_ONLY_TEXT = /^\d{4}-\d{2}-\d{2}$/u;
const RFC3339_TEXT = /^\d{4}-\d{2}-\d{2}[Tt]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:[Zz]|[+-]\d{2}:\d{2})$/u;
const RFC2822_TEXT =
  /^(?:[A-Za-z]{3},\s*)?(\d{1,2})\s+([A-Za-z]{3})\s+(\d{4})\s+\d{2}:\d{2}:\d{2}\s+(?:[A-Za-z]{3}|[+-]\d{4})$/u;
const UNIX_MS_CUTOFF = 100_000_000_000n;
const I64_MIN = -(2n ** 63n);
const I64_MAX = 2n ** 63n - 1n;
const MONTHS: Readonly<Record<string, number>> = {
  jan: 1,
  feb: 2,
  mar: 3,
  apr: 4,
  may: 5,
  jun: 6,
  jul: 7,
  aug: 8,
  sep: 9,
  oct: 10,
  nov: 11,
  dec: 12,
};

function validCalendarDate(year: number, month: number, day: number): boolean {
  if (!Number.isInteger(year) || !Number.isInteger(month) || !Number.isInteger(day)) {
    return false;
  }
  const date = new Date(0);
  date.setUTCHours(0, 0, 0, 0);
  date.setUTCFullYear(year, month - 1, day);
  return (
    date.getUTCFullYear() === year && date.getUTCMonth() === month - 1 && date.getUTCDate() === day
  );
}

function parsedDate(text: string): number | undefined {
  const parsed = Date.parse(text);
  return Number.isNaN(parsed) ? undefined : parsed;
}

function dateText(text: string): number | undefined {
  const raw = text.trim();
  if (raw.length === 0) return undefined;
  if (DATE_ONLY_TEXT.test(raw)) {
    const [year, month, day] = raw.split('-').map(Number);
    if (!validCalendarDate(year ?? Number.NaN, month ?? Number.NaN, day ?? Number.NaN)) {
      return undefined;
    }
    return parsedDate(`${raw}T00:00:00.000Z`);
  }
  if (RFC3339_TEXT.test(raw)) {
    const [year, month, day] = raw.slice(0, 10).split('-').map(Number);
    if (!validCalendarDate(year ?? Number.NaN, month ?? Number.NaN, day ?? Number.NaN)) {
      return undefined;
    }
    return parsedDate(raw);
  }
  const rfc2822 = RFC2822_TEXT.exec(raw);
  if (rfc2822 !== null) {
    const month = MONTHS[(rfc2822[2] ?? '').toLowerCase()];
    if (
      !validCalendarDate(Number(rfc2822[3]), month ?? Number.NaN, Number(rfc2822[1])) ||
      month === undefined
    ) {
      return undefined;
    }
    return parsedDate(raw);
  }
  if (!INTEGER_TEXT.test(raw)) return undefined;
  try {
    const value = BigInt(raw);
    if (value < I64_MIN || value > I64_MAX) return undefined;
    const milliseconds = value < -UNIX_MS_CUTOFF || value > UNIX_MS_CUTOFF ? value : value * 1000n;
    if (milliseconds < I64_MIN || milliseconds > I64_MAX) return undefined;
    return Number(milliseconds);
  } catch {
    return undefined;
  }
}

function numberValue(value: MockFacetScalar): number | undefined {
  if (typeof value === 'number') return Number.isFinite(value) ? value : undefined;
  const text = value.trim();
  if (!DECIMAL_TEXT.test(text)) return undefined;
  const parsed = Number(text);
  return Number.isFinite(parsed) ? parsed : undefined;
}

function dateValue(value: MockFacetScalar): number | undefined {
  if (typeof value === 'number') {
    if (!Number.isFinite(value) || !Number.isInteger(value)) return undefined;
    return dateText(value.toString());
  }
  return dateText(value);
}

type FacetKind = 'number' | 'date';

function kindsBetween(left: MockFacetScalar, right: MockFacetScalar): ReadonlySet<FacetKind> {
  const kinds = new Set<FacetKind>();
  if (numberValue(left) !== undefined && numberValue(right) !== undefined) kinds.add('number');
  if (dateValue(left) !== undefined && dateValue(right) !== undefined) kinds.add('date');
  return kinds;
}

function equalScalar(left: MockFacetScalar, right: MockFacetScalar): boolean {
  for (const kind of kindsBetween(left, right)) {
    if (kind === 'number' && numberValue(left) === numberValue(right)) return true;
    if (kind === 'date' && dateValue(left) === dateValue(right)) return true;
  }
  return (
    typeof left === 'string' &&
    typeof right === 'string' &&
    left.trim().toLowerCase() === right.trim().toLowerCase()
  );
}

function compare(
  left: MockFacetScalar,
  right: MockFacetScalar,
  kind: FacetKind,
  operator: '>=' | '<=',
): boolean {
  const leftValue = kind === 'number' ? numberValue(left) : dateValue(left);
  const rightValue = kind === 'number' ? numberValue(right) : dateValue(right);
  if (leftValue === undefined || rightValue === undefined) return false;
  return operator === '>=' ? leftValue >= rightValue : leftValue <= rightValue;
}

interface RangeBounds {
  readonly min?: MockFacetScalar;
  readonly max?: MockFacetScalar;
}

function rangeBounds(value: unknown): RangeBounds | undefined {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return undefined;
  const record = value as Record<string, unknown>;
  const hasMin = Object.hasOwn(record, 'min');
  const hasMax = Object.hasOwn(record, 'max');
  if (!hasMin && !hasMax) return undefined;
  const min = hasMin ? scalar(record.min) : undefined;
  const max = hasMax ? scalar(record.max) : undefined;
  if ((hasMin && min === undefined) || (hasMax && max === undefined)) return undefined;
  if (min === undefined && max === undefined) return undefined;
  return {
    ...(min === undefined ? {} : { min }),
    ...(max === undefined ? {} : { max }),
  };
}

function rangeMatch(stored: MockFacetScalar, bounds: RangeBounds): boolean {
  const { min, max } = bounds;
  if (min !== undefined && max !== undefined) {
    const shared = [...kindsBetween(stored, min)].filter((kind) =>
      kindsBetween(stored, max).has(kind),
    );
    return shared.some(
      (kind) => compare(stored, min, kind, '>=') && compare(stored, max, kind, '<='),
    );
  }
  if (min !== undefined) {
    return [...kindsBetween(stored, min)].some((kind) => compare(stored, min, kind, '>='));
  }
  if (max !== undefined) {
    return [...kindsBetween(stored, max)].some((kind) => compare(stored, max, kind, '<='));
  }
  return false;
}

function includeExclude(value: unknown):
  | {
      readonly include: readonly MockFacetScalar[];
      readonly exclude: readonly MockFacetScalar[];
    }
  | undefined {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return undefined;
  const record = value as Record<string, unknown>;
  if (!Object.hasOwn(record, 'include') && !Object.hasOwn(record, 'exclude')) return undefined;
  const include = scalarList(record.include ?? []);
  const exclude = scalarList(record.exclude ?? []);
  if (include === undefined || exclude === undefined) return undefined;
  return { include, exclude };
}

function matchesFilter(stored: readonly MockFacetScalar[], filter: FacetFilterDto): boolean {
  switch (filter.op) {
    case 'eq': {
      const expected = scalar(filter.value);
      return expected !== undefined && stored.some((value) => equalScalar(value, expected));
    }
    case 'in': {
      if (Array.isArray(filter.value)) {
        const expected = scalarList(filter.value);
        return (
          expected !== undefined &&
          expected.length > 0 &&
          stored.some((value) => expected.some((candidate) => equalScalar(value, candidate)))
        );
      }
      const selection = includeExclude(filter.value);
      if (selection === undefined) return false;
      const included =
        selection.include.length === 0 ||
        stored.some((value) =>
          selection.include.some((candidate) => equalScalar(value, candidate)),
        );
      const excluded = stored.some((value) =>
        selection.exclude.some((candidate) => equalScalar(value, candidate)),
      );
      return included && !excluded;
    }
    case 'range': {
      const bounds = rangeBounds(filter.value);
      return bounds !== undefined && stored.some((value) => rangeMatch(value, bounds));
    }
    case 'gte':
    case 'lte': {
      const expected = scalar(filter.value);
      if (expected === undefined) return false;
      const bounds = filter.op === 'gte' ? { min: expected } : { max: expected };
      return stored.some((value) => rangeMatch(value, bounds));
    }
  }
}

/** Applies all predicates to one record; a missing key never satisfies a positive predicate. */
export function mockRecordMatchesFacets(
  values: MockFacetValues,
  filters: readonly FacetFilterDto[],
): boolean {
  validateMockFacetFilters(filters);
  return filters.every((filter) => {
    const stored = Object.hasOwn(values, filter.key) ? (values[filter.key] ?? []) : [];
    return matchesFilter(stored, filter);
  });
}

/** Stable filter identity for mock analysis fingerprints and evidence caches. */
export function mockFacetFingerprint(filters: readonly FacetFilterDto[]): string {
  const serialized = JSON.stringify(filters);
  let hash = 2_166_136_261;
  for (let index = 0; index < serialized.length; index += 1) {
    hash = Math.imul(hash ^ serialized.charCodeAt(index), 16_777_619);
  }
  return (hash >>> 0).toString(36);
}

const MAX_FACET_FILTERS = 32;
const MAX_FACET_VALUES = 256;
const MAX_FACET_TEXT_BYTES = 8 * 1024;
const MAX_SQLITE_BIND_PARAMETERS = 32_766;
const CATALOG_VISIBILITY_FACET_PARAMETER_START = 12;
const TEXT_ENCODER = new TextEncoder();
const CONTROL_CHARACTER = /[\p{Cc}]/u;

interface NumericAlternative {
  readonly kind: FacetKind;
  readonly value: number;
}

function invalidFacet(): never {
  throw new MockClientError('invalidRequest', 'invalid facet filter');
}

function textBytes(text: string): number {
  return TEXT_ENCODER.encode(text).length;
}

function validScalar(value: unknown): value is MockFacetScalar {
  if (typeof value === 'number') return Number.isFinite(value);
  return (
    typeof value === 'string' && value.trim().length > 0 && textBytes(value) <= MAX_FACET_TEXT_BYTES
  );
}

function objectRecord(value: unknown): Record<string, unknown> | undefined {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return undefined;
  return value as Record<string, unknown>;
}

function onlyKeys(record: Record<string, unknown>, allowed: readonly string[]): boolean {
  return Object.keys(record).every((key) => allowed.includes(key));
}

function numericAlternatives(value: MockFacetScalar): NumericAlternative[] {
  const alternatives: NumericAlternative[] = [];
  const date = dateValue(value);
  if (date !== undefined) alternatives.push({ kind: 'date', value: date });
  const number = numberValue(value);
  if (number !== undefined) alternatives.push({ kind: 'number', value: number });
  return alternatives;
}

/** Number of parameters equality_alternatives allocates, excluding the facet key. */
function equalityBindCount(value: MockFacetScalar): number {
  const numeric = numericAlternatives(value).length;
  if (typeof value !== 'string') return numeric;
  return numeric + 2 + (dateValue(value) === undefined ? 0 : 1);
}

function validatedList(value: unknown): readonly MockFacetScalar[] {
  if (!Array.isArray(value) || value.length > MAX_FACET_VALUES) invalidFacet();
  if (!value.every(validScalar)) invalidFacet();
  return value as readonly MockFacetScalar[];
}

function validatedIncludeExclude(value: unknown): {
  readonly include: readonly MockFacetScalar[];
  readonly exclude: readonly MockFacetScalar[];
} {
  const record = objectRecord(value);
  if (record === undefined || !onlyKeys(record, ['include', 'exclude'])) invalidFacet();
  const include = Object.hasOwn(record, 'include') ? validatedList(record.include) : [];
  const exclude = Object.hasOwn(record, 'exclude') ? validatedList(record.exclude) : [];
  if (include.length === 0 && exclude.length === 0) invalidFacet();
  return { include, exclude };
}

function rangeBound(
  record: Record<string, unknown>,
  key: 'min' | 'max',
): MockFacetScalar | undefined {
  if (!Object.hasOwn(record, key)) return undefined;
  const value = record[key];
  if (value === null) return undefined;
  if (value === undefined || !validScalar(value)) invalidFacet();
  return value;
}

function validateRangeOrder(
  min: MockFacetScalar | undefined,
  max: MockFacetScalar | undefined,
): void {
  if (min === undefined || max === undefined) return;
  const maxValues = numericAlternatives(max);
  let sharedKind = false;
  for (const lower of numericAlternatives(min)) {
    const upper = maxValues.find((candidate) => candidate.kind === lower.kind);
    if (upper === undefined) continue;
    sharedKind = true;
    if (lower.value > upper.value) invalidFacet();
  }
  if (!sharedKind) invalidFacet();
}

function rangeBindCount(
  min: MockFacetScalar | undefined,
  max: MockFacetScalar | undefined,
): number {
  if (min === undefined || max === undefined) {
    const bound = min ?? max;
    return bound === undefined ? 0 : numericAlternatives(bound).length;
  }
  const minValues = numericAlternatives(min);
  const maxValues = numericAlternatives(max);
  const kinds = new Set<FacetKind>();
  for (const lower of minValues) {
    if (maxValues.some((candidate) => candidate.kind === lower.kind)) kinds.add(lower.kind);
  }
  let count = 0;
  for (const kind of kinds) {
    if (minValues.some((candidate) => candidate.kind === kind)) count += 1;
    if (maxValues.some((candidate) => candidate.kind === kind)) count += 1;
  }
  return count;
}

function validateFilter(filter: unknown, addBinds: (count: number) => void): void {
  const record = objectRecord(filter);
  if (
    record === undefined ||
    !onlyKeys(record, ['key', 'op', 'value']) ||
    !Object.hasOwn(record, 'key') ||
    !Object.hasOwn(record, 'op') ||
    !Object.hasOwn(record, 'value')
  ) {
    invalidFacet();
  }
  const { key, op, value } = record;
  if (
    typeof key !== 'string' ||
    key.trim().length === 0 ||
    textBytes(key) > MAX_FACET_TEXT_BYTES ||
    CONTROL_CHARACTER.test(key) ||
    (op !== 'eq' && op !== 'in' && op !== 'range' && op !== 'gte' && op !== 'lte')
  ) {
    invalidFacet();
  }

  switch (op) {
    case 'eq': {
      if (!validScalar(value)) invalidFacet();
      addBinds(1 + equalityBindCount(value));
      return;
    }
    case 'in': {
      if (Array.isArray(value)) {
        const values = validatedList(value);
        // The backend emits a false predicate without allocating the key for [].
        if (values.length === 0) return;
        addBinds(1);
        for (const item of values) addBinds(equalityBindCount(item));
        return;
      }
      const selection = validatedIncludeExclude(value);
      addBinds(1);
      for (const item of selection.include) addBinds(equalityBindCount(item));
      for (const item of selection.exclude) addBinds(equalityBindCount(item));
      return;
    }
    case 'range': {
      const range = objectRecord(value);
      if (range === undefined || !onlyKeys(range, ['min', 'max'])) invalidFacet();
      const min = rangeBound(range, 'min');
      const max = rangeBound(range, 'max');
      if (min === undefined && max === undefined) invalidFacet();
      for (const bound of [min, max]) {
        if (bound !== undefined && numericAlternatives(bound).length === 0) invalidFacet();
      }
      validateRangeOrder(min, max);
      addBinds(1 + rangeBindCount(min, max));
      return;
    }
    case 'gte':
    case 'lte': {
      if (!validScalar(value)) invalidFacet();
      const alternatives = numericAlternatives(value);
      if (alternatives.length === 0) invalidFacet();
      addBinds(1 + alternatives.length);
      return;
    }
  }
}

/** Validates the same DTO shape and strictest catalog bind budget as the worker. */
export function validateMockFacetFilters(filters: readonly FacetFilterDto[]): void {
  if (!Array.isArray(filters) || filters.length > MAX_FACET_FILTERS) invalidFacet();
  let binds = 0;
  const addBinds = (count: number): void => {
    binds += count;
    if (CATALOG_VISIBILITY_FACET_PARAMETER_START + binds - 1 > MAX_SQLITE_BIND_PARAMETERS) {
      invalidFacet();
    }
  };
  for (const filter of filters) validateFilter(filter, addBinds);
}
