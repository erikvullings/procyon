import { describe, expect, it } from 'vitest';
import { setLocale } from '../../i18n';
import type { EntrySummary } from '../../models';
import {
  assignFacetType,
  assignRole,
  automaticFacetTypeForRoles,
  canIndex,
  facetsFromMapping,
  isJsonlFile,
  mappingFromRoles,
  mappingValidationError,
  rolesForKey,
  rolesFromMapping,
} from './jsonl-index';

describe('jsonl index roles', () => {
  it('turns a suggested mapping into roles and back, keeping the key order of the file', () => {
    const roles = rolesFromMapping({
      title: 'title',
      body: ['summary', 'text'],
      source: 'channel.title',
      reference: 'url',
      date: 'pub_date',
      extra: ['viewsCount'],
      keep: ['channel.name'],
    });
    const order = [
      'channel.title',
      'summary',
      'text',
      'title',
      'url',
      'pub_date',
      'viewsCount',
      'channel.name',
    ];
    expect(mappingFromRoles(roles, order)).toEqual({
      title: 'title',
      body: ['summary', 'text'],
      source: 'channel.title',
      reference: 'url',
      date: 'pub_date',
      extra: ['viewsCount'],
      keep: ['channel.name'],
    });
  });

  it('keeps facet types independent from roles and in file key order', () => {
    const mapping = {
      title: 'title',
      body: ['text'],
      keep: ['viewsCount'],
      facets: [['viewsCount', 'number']],
    } as Parameters<typeof rolesFromMapping>[0];
    const roles = rolesFromMapping(mapping);
    const facets = facetsFromMapping(mapping);
    expect(facets.get('viewsCount')).toBe('number');
    const updated = assignFacetType(facets, 'viewsCount', 'category');
    expect(mappingFromRoles(roles, ['text', 'viewsCount', 'title'], updated).facets).toEqual([
      ['viewsCount', 'category'],
    ]);
    expect(assignFacetType(updated, 'viewsCount', 'none').has('viewsCount')).toBe(false);
  });

  it('rejects canonical collisions and facets on searchable roles', () => {
    const base = {
      title: 'title',
      body: ['text'],
      source: 'channel.title',
      extra: ['meta'],
      keep: ['views'],
    } as Parameters<typeof mappingValidationError>[0];
    expect(mappingValidationError(base)).toBeUndefined();
    expect(mappingValidationError({ ...base, facets: [['source', 'category']] })).toBeDefined();
    expect(mappingValidationError({ ...base, facets: [['text', 'text']] })).toBeDefined();
    expect(mappingValidationError({ ...base, facets: [['meta', 'category']] })).toBeDefined();
    expect(mappingValidationError({ ...base, facets: [['title', 'text']] })).toBeDefined();
    expect(mappingValidationError({ ...base, facets: [['views', 'number']] })).toBeUndefined();
  });

  it('rejects ASCII controls in facet keys', () => {
    const base = {
      title: 'title',
      body: ['text'],
    } as Parameters<typeof mappingValidationError>[0];
    for (const key of ['bad\0key', 'bad\nkey', 'bad\tkey', 'bad\u007fkey']) {
      expect(mappingValidationError({ ...base, facets: [[key, 'text']] })).toBe(
        'A facet key contains a control character.',
      );
    }
  });

  it('localises mapping validation messages', () => {
    setLocale('nl');
    try {
      const mapping = {
        title: 'title',
        body: ['text'],
        facets: [['bad\nkey', 'text']],
      } as Parameters<typeof mappingValidationError>[0];
      expect(mappingValidationError(mapping)).toBe('Een facetsleutel bevat een stuurteken.');
    } finally {
      setLocale('en');
    }
  });

  it('accepts legacy standard-role overlaps and only rejects configured canonical collisions', () => {
    const legacy = {
      title: 'text',
      body: ['text'],
      source: 'text',
      reference: 'text',
      date: 'text',
      extra: ['text'],
    } as Parameters<typeof mappingValidationError>[0];
    expect(mappingValidationError(legacy)).toBeUndefined();

    const withoutSource = {
      title: 'title',
      body: ['text'],
      facets: [['source', 'category']],
    } as Parameters<typeof mappingValidationError>[0];
    expect(mappingValidationError(withoutSource)).toBeUndefined();
    expect(mappingValidationError({ ...withoutSource, source: 'channel' })).toBeDefined();
  });

  it('represents overlapping standard roles as multiple automatic facets', () => {
    const roles = rolesFromMapping({
      source: 'shared',
      reference: 'shared',
      date: 'shared',
    });

    expect(automaticFacetTypeForRoles(rolesForKey(roles, 'shared'))).toBe('multiple');
    expect(mappingFromRoles(roles, ['shared']).facets).toBeUndefined();
  });

  it('preserves unrelated roles when editing a legacy overlapping key', () => {
    const roles = rolesFromMapping({
      title: 'shared',
      body: ['shared'],
      source: 'shared',
      reference: 'shared',
      date: 'shared',
      keep: ['shared'],
    });

    const edited = assignRole(roles, 'shared', 'extra');

    expect(mappingFromRoles(edited, ['shared'])).toEqual({
      title: 'shared',
      body: ['shared'],
      source: 'shared',
      reference: 'shared',
      date: 'shared',
      extra: ['shared'],
      keep: ['shared'],
    });
  });

  it('moves a single-valued role to the key chosen last but lets body keys accumulate', () => {
    let roles = rolesFromMapping({ title: 'title', body: ['text'] });
    roles = assignRole(roles, 'headline', 'title');
    roles = assignRole(roles, 'summary', 'body');
    const mapping = mappingFromRoles(roles, ['headline', 'summary', 'text', 'title']);
    expect(mapping.title).toBe('headline');
    expect(mapping.body).toEqual(['summary', 'text']);
    expect(roles.has('title')).toBe(false);
  });

  it('clears a key with the none role and needs a title or body to index', () => {
    let roles = rolesFromMapping({ source: 'channel', extra: ['views'] });
    expect(canIndex(roles)).toBe(false);
    roles = assignRole(roles, 'text', 'body');
    expect(canIndex(roles)).toBe(true);
    roles = assignRole(roles, 'text', 'none');
    expect(canIndex(roles)).toBe(false);
  });

  it('recognises jsonl and ndjson files only', () => {
    const entry = (name: string, kind: EntrySummary['kind'] = 'file'): EntrySummary =>
      ({ name, kind }) as EntrySummary;
    expect(isJsonlFile(entry('feed.JSONL'))).toBe(true);
    expect(isJsonlFile(entry('feed.ndjson'))).toBe(true);
    expect(isJsonlFile(entry('feed.json'))).toBe(false);
    expect(isJsonlFile(entry('dir.jsonl', 'directory'))).toBe(false);
  });
});
