import { describe, expect, it } from 'vitest';
import { retainedFieldsOf } from './retained-fields';

describe('retainedFieldsOf', () => {
  const retained = [
    { key: 'channel.name', value: 'Chan' },
    { key: 'viewsCount', value: '1200' },
  ];

  it('reads the fields from plain, exact-wrapped and span provenance', () => {
    const record = { kind: 'jsonlRecord', line: 3, byte_offset: 9, retained };
    expect(retainedFieldsOf(JSON.stringify(record))).toEqual(retained);
    expect(retainedFieldsOf(JSON.stringify({ kind: 'exact', value: record }))).toEqual(retained);
    expect(retainedFieldsOf(JSON.stringify({ kind: 'span', first: record, last: record }))).toEqual(
      retained,
    );
  });

  it('is empty without fields or for unrelated and malformed provenance', () => {
    expect(retainedFieldsOf('')).toEqual([]);
    expect(retainedFieldsOf('not json retained')).toEqual([]);
    expect(retainedFieldsOf(JSON.stringify({ kind: 'jsonlRecord', line: 1 }))).toEqual([]);
    expect(retainedFieldsOf(JSON.stringify({ retained: [{ key: 1 }] }))).toEqual([]);
  });
});
