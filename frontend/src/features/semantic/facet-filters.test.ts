import { describe, expect, it } from 'vitest';

import { EMPTY_FACET_FILTER_DRAFT, facetFiltersFromDraft, withFacetFilters } from './facet-filters';

describe('facet filters', () => {
  it('builds typed date, source and numeric filters from the picker draft', () => {
    const result = facetFiltersFromDraft({
      fromDate: '2024-01-02',
      toDate: '2024-01-03',
      includeSources: 'email, web\nemail',
      excludeSources: 'social',
      numericKey: ' views ',
      minimum: '10',
      maximum: '100',
    });

    expect(result).toEqual({
      ok: true,
      filters: [
        {
          key: 'published_at',
          op: 'range',
          value: { min: Date.UTC(2024, 0, 2), max: Date.UTC(2024, 0, 3, 23, 59, 59, 999) },
        },
        { key: 'source', op: 'in', value: { include: ['email', 'web'], exclude: ['social'] } },
        { key: 'views', op: 'range', value: { min: 10, max: 100 } },
      ],
    });
  });

  it('leaves an empty draft unfiltered and trims source values', () => {
    expect(facetFiltersFromDraft(EMPTY_FACET_FILTER_DRAFT)).toEqual({ ok: true, filters: [] });
    expect(
      facetFiltersFromDraft({
        ...EMPTY_FACET_FILTER_DRAFT,
        includeSources: ' email, ,web ',
      }),
    ).toEqual({
      ok: true,
      filters: [{ key: 'source', op: 'in', value: { include: ['email', 'web'], exclude: [] } }],
    });
  });

  it('keeps quoted commas inside source values', () => {
    expect(
      facetFiltersFromDraft({
        ...EMPTY_FACET_FILTER_DRAFT,
        includeSources: '"ACME, Inc.", web',
      }),
    ).toEqual({
      ok: true,
      filters: [
        { key: 'source', op: 'in', value: { include: ['ACME, Inc.', 'web'], exclude: [] } },
      ],
    });
  });

  it('rejects reversed dates and numeric ranges', () => {
    expect(
      facetFiltersFromDraft({
        ...EMPTY_FACET_FILTER_DRAFT,
        fromDate: '2024-02-02',
        toDate: '2024-02-01',
      }),
    ).toEqual({ ok: false, error: 'dateOrder' });
    expect(
      facetFiltersFromDraft({
        ...EMPTY_FACET_FILTER_DRAFT,
        numericKey: 'views',
        minimum: '20',
        maximum: '10',
      }),
    ).toEqual({ ok: false, error: 'numericOrder' });
  });

  it('requires a numeric key and finite numbers', () => {
    expect(facetFiltersFromDraft({ ...EMPTY_FACET_FILTER_DRAFT, minimum: '10' })).toEqual({
      ok: false,
      error: 'numericKeyRequired',
    });
    expect(
      facetFiltersFromDraft({
        ...EMPTY_FACET_FILTER_DRAFT,
        numericKey: 'views',
        minimum: 'not-a-number',
      }),
    ).toEqual({ ok: false, error: 'invalidNumber' });
  });

  it('adds facets to a request without changing its existing fields', () => {
    const request = { scope: { kind: 'entireLibrary' }, maxThemes: 4 };
    expect(withFacetFilters(request, [])).toEqual(request);
    expect(
      withFacetFilters(request, [
        { key: 'source', op: 'in', value: { include: ['email'], exclude: [] } },
      ]),
    ).toEqual({
      ...request,
      facets: [{ key: 'source', op: 'in', value: { include: ['email'], exclude: [] } }],
    });
  });
});
