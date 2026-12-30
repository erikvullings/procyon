import { describe, expect, it } from 'vitest';
import type { EntrySummary } from '../../models';
import { buildCleanupReport, parseJunkPatterns } from './cleanup-report';

const entry = (name: string, size: number, modifiedAt?: string, kind = 'file'): EntrySummary => ({
  id: name,
  location: { providerId: 'local', uri: `file:///folder/${name}` },
  name,
  kind: kind as EntrySummary['kind'],
  size,
  ...(modifiedAt === undefined ? {} : { modifiedAt }),
  hidden: false,
  readOnly: false,
  metadataRevision: 0,
});

describe('buildCleanupReport', () => {
  const listed = [
    entry('a.LOG', 10, '2024-05-01T00:00:00Z'),
    entry('b.log', 30, '2020-01-01T00:00:00Z'),
    entry('photo.jpg', 25),
    entry('.DS_Store', 1),
    entry('scratch.tmp', 2),
    entry('node_modules', 0, undefined, 'directory'),
  ];
  const names = (entries: readonly EntrySummary[]) => entries.map(({ name }) => name);

  it('groups files by extension, biggest group first', () => {
    const { byType } = buildCleanupReport(listed, []);
    expect(byType.map(({ extension, bytes }) => [extension, bytes])).toEqual([
      ['log', 40],
      ['jpg', 25],
      ['tmp', 2],
      ['', 1],
    ]);
  });

  it('ranks files by size and by age, leaving out those without a date', () => {
    const report = buildCleanupReport(listed, []);
    expect(names(report.largest).slice(0, 2)).toEqual(['b.log', 'photo.jpg']);
    expect(names(report.oldest)).toEqual(['b.log', 'a.LOG']);
  });

  it('finds junk by the given patterns, folders included, and takes the dot literally', () => {
    const report = buildCleanupReport(
      [...listed, entry('xDS_Store', 1)],
      parseJunkPatterns('.DS_Store, *.tmp\nnode_modules, *'),
    );
    expect(names(report.junk)).toEqual(['.DS_Store', 'scratch.tmp', 'node_modules']);
  });
});
