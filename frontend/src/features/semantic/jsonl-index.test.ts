import { describe, expect, it } from 'vitest';
import type { EntrySummary } from '../../models';
import {
  assignRole,
  canIndex,
  isJsonlFile,
  mappingFromRoles,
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
