import { describe, expect, it } from 'vitest';
import type { EntrySummary } from '../../models';
import {
  buildComicCompression,
  type ComicCompressionForm,
  defaultComicForm,
  isComicEntry,
} from './comic-compression';

function entry(name: string, kind: EntrySummary['kind'] = 'file'): EntrySummary {
  return { name, kind, extension: name.split('.').pop() } as EntrySummary;
}

describe('isComicEntry', () => {
  it('accepts CBR and CBZ files in any letter case and folders', () => {
    expect(isComicEntry(entry('Book.cbz'))).toBe(true);
    expect(isComicEntry(entry('Book.CBR'))).toBe(true);
    expect(isComicEntry(entry('Shelf', 'directory'))).toBe(true);
  });

  it('refuses other files', () => {
    expect(isComicEntry(entry('Book.zip'))).toBe(false);
    expect(isComicEntry(entry('Book.pdf'))).toBe(false);
  });
});

describe('buildComicCompression', () => {
  it('turns the defaults into a request', () => {
    expect(buildComicCompression(defaultComicForm())).toEqual({
      quality: 80,
      targetHeight: 1800,
      maxDimension: 1200,
      resizeMode: 'height',
      format: 'webp',
      landscape: 'keep',
      skipCompression: false,
      minSavings: 5,
      output: 'copy',
      copyNaming: 'optimized',
    });
  });

  it('refuses numbers outside their ranges or not whole', () => {
    const bad: Partial<ComicCompressionForm>[] = [
      { quality: '0' },
      { quality: '101' },
      { quality: '80.5' },
      { quality: '' },
      { targetHeight: '0' },
      { maxDimension: 'x' },
      { minSavings: '-1' },
      { minSavings: '100.5' },
      { minSavings: '' },
    ];
    for (const patch of bad) {
      expect(buildComicCompression({ ...defaultComicForm(), ...patch })).toBeUndefined();
    }
  });

  it('passes the output choice through unchanged', () => {
    const request = buildComicCompression({
      ...defaultComicForm(),
      output: 'overwrite',
      copyNaming: 'compressed',
    });
    expect(request?.output).toBe('overwrite');
    expect(request?.copyNaming).toBe('compressed');
  });
});
