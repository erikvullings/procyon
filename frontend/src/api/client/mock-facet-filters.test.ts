import { describe, expect, it } from 'vitest';

import type { FacetFilterDto } from '../generated/models';
import {
  mockFacetValues,
  mockRecordMatchesFacets,
  validateMockFacetFilters,
} from './mock-facet-filters';

const emptyMembership = (): FacetFilterDto => ({
  key: 'source',
  op: 'in',
  value: [],
});

const includeOnly = (values: string[]): FacetFilterDto => ({
  key: 'source',
  op: 'in',
  value: { include: values, exclude: [] },
});

describe('mock facet DTO validation', () => {
  it('accepts backend date forms but rejects JavaScript-only date coercion', () => {
    for (const value of [
      '2023-11-14T22:13:20Z',
      'Tue, 14 Nov 2023 22:13:20 +0000',
      '2023-11-14',
      '1700000000',
      '1700000000123',
    ]) {
      expect(() =>
        validateMockFacetFilters([{ key: 'published_at', op: 'gte', value }]),
      ).not.toThrow();
    }
    expect(() =>
      validateMockFacetFilters([{ key: 'published_at', op: 'gte', value: '11/14/2023' }]),
    ).toThrow();
  });

  it('keeps an empty membership list valid and false', () => {
    const filters = [emptyMembership()];
    expect(() => validateMockFacetFilters(filters)).not.toThrow();
    expect(mockRecordMatchesFacets({ source: ['news'] }, filters)).toBe(false);
  });

  it('handles prototype-named facet keys as data without inherited lookups', () => {
    const values = mockFacetValues(
      JSON.parse('{"__proto__":["news"],"constructor":["wire"]}') as Record<
        string,
        readonly (string | number)[]
      >,
    );
    expect(Object.getPrototypeOf(values)).toBeNull();
    expect(mockRecordMatchesFacets(values, [{ key: '__proto__', op: 'eq', value: 'news' }])).toBe(
      true,
    );
    expect(mockRecordMatchesFacets(values, [{ key: 'constructor', op: 'eq', value: 'wire' }])).toBe(
      true,
    );

    for (const key of ['__proto__', 'constructor']) {
      expect(mockRecordMatchesFacets({}, [{ key, op: 'eq', value: 'news' }])).toBe(false);
    }
  });

  it.each([
    { key: '', op: 'eq', value: 'news' },
    { key: 'source', op: 'eq', value: ' ' },
    { key: 'views', op: 'eq', value: Number.NaN },
    { key: 'source', op: 'eq', value: { nested: true } },
    { key: 'source', op: 'in', value: { include: [], exclude: [] } },
    { key: 'published_at', op: 'range', value: {} },
    {
      key: 'published_at',
      op: 'range',
      value: { min: '2024-01-01', max: 100.5 },
    },
    {
      key: 'published_at',
      op: 'range',
      value: { min: '2026-01-01', max: '2025-01-01' },
    },
    { key: 'source', op: 'gte', value: 'news' },
    { key: 'source', op: 'eq', value: 'x'.repeat(8193) },
    { key: 'x'.repeat(8193), op: 'eq', value: 'news' },
    { key: 'source', op: 'in', value: Array.from({ length: 257 }, () => 'news') },
  ] as FacetFilterDto[])('rejects malformed filter $key $op', (filter) => {
    expect(() => validateMockFacetFilters([filter])).toThrow();
  });

  it('rejects unknown fields and missing values instead of ignoring them', () => {
    const unknownField = {
      key: 'source',
      op: 'eq',
      value: 'news',
      extra: true,
    } as unknown as FacetFilterDto;
    const missingValue = { key: 'source', op: 'eq' } as unknown as FacetFilterDto;
    expect(() => validateMockFacetFilters([unknownField])).toThrow();
    expect(() => validateMockFacetFilters([missingValue])).toThrow();
    expect(() => validateMockFacetFilters(Array.from({ length: 33 }, emptyMembership))).toThrow();
  });

  it('accepts the exact strictest bind boundary and rejects the next filter over it', () => {
    const worst = (): FacetFilterDto => ({
      key: 'source',
      op: 'in',
      value: {
        include: Array.from({ length: 256 }, () => '1'),
        exclude: Array.from({ length: 256 }, () => '1'),
      },
    });
    const filters: FacetFilterDto[] = [
      ...Array.from({ length: 12 }, worst),
      ...Array.from({ length: 4 }, () => includeOnly(Array.from({ length: 100 }, () => '1'))),
      includeOnly(['1', '1', 'news', 'news', 'news', 'news']),
      ...Array.from({ length: 15 }, emptyMembership),
    ];
    expect(filters).toHaveLength(32);
    // 12 * 2561 + 4 * 501 + 19 facet binds = 32,755, exactly the
    // 32,766th parameter after the eleven catalog visibility parameters.
    expect(() => validateMockFacetFilters(filters)).not.toThrow();

    const overBudget: FacetFilterDto[] = filters.map(
      (filter, index): FacetFilterDto =>
        index === 17 ? { key: 'views', op: 'eq', value: 1.5 } : filter,
    );
    expect(() => validateMockFacetFilters(overBudget)).toThrow();
  });
});
