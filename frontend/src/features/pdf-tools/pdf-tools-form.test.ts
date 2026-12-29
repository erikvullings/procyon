import { describe, expect, it } from 'vitest';
import type { EntrySummary } from '../../models';
import { actionsFor, DEFAULT_PDF_FORM, moveUp, pdfEditOf, pdfSources } from './pdf-tools-form';

const file = (name: string): EntrySummary => ({ name, kind: 'file' }) as EntrySummary;

describe('PDF tools form', () => {
  it('offers the actions that fit the selection', () => {
    expect(actionsFor(pdfSources([file('a.pdf')]))).toEqual([
      'split',
      'extract',
      'delete',
      'rotate',
      'compress',
    ]);
    expect(actionsFor(pdfSources([file('a.pdf'), file('b.PDF')]))[0]).toBe('merge');
    expect(actionsFor(pdfSources([file('a.jpg'), file('b.png')]))).toEqual(['imagesToPdf']);
    expect(actionsFor(pdfSources([file('a.pdf'), file('b.png'), file('c.txt')]))).toEqual([]);
  });

  it('splits by part size or by ranges', () => {
    const form = { ...DEFAULT_PDF_FORM, action: 'split' as const };

    expect(pdfEditOf({ ...form, every: '3' })).toEqual({ action: 'split', every: 3 });
    expect(pdfEditOf({ ...form, splitBy: 'ranges', pages: '1-2, 5-' })).toEqual({
      action: 'split',
      pages: '1-2, 5-',
    });
    expect(pdfEditOf({ ...form, every: '0' })).toBeUndefined();
  });

  it('refuses a page selection that is empty or not a list of ranges', () => {
    for (const pages of ['', 'all', '1;2', '-3']) {
      expect(pdfEditOf({ ...DEFAULT_PDF_FORM, action: 'extract', pages })).toBeUndefined();
    }
  });

  it('turns all pages when none are named', () => {
    expect(pdfEditOf({ ...DEFAULT_PDF_FORM, action: 'rotate', degrees: 270 })).toEqual({
      action: 'rotate',
      degrees: 270,
    });
  });

  it('sends the password only when one was typed', () => {
    const form = { ...DEFAULT_PDF_FORM, action: 'compress' as const };

    expect(pdfEditOf(form)).toEqual({ action: 'compress', compression: 'email' });
    expect(pdfEditOf({ ...form, password: 's', removeProtection: true })).toEqual({
      action: 'compress',
      compression: 'email',
      password: 's',
      removeProtection: true,
    });
  });

  it('refuses a result name that is a path', () => {
    expect(pdfEditOf({ ...DEFAULT_PDF_FORM, action: 'merge', name: 'a/b.pdf' })).toBeUndefined();
    expect(pdfEditOf({ ...DEFAULT_PDF_FORM, action: 'merge', name: 'all' })).toEqual({
      action: 'merge',
      name: 'all.pdf',
    });
  });

  it('names split parts from a template that numbers them and is not a path', () => {
    const form = { ...DEFAULT_PDF_FORM, action: 'split' as const };

    expect(pdfEditOf({ ...form, nameTemplate: ' {name} {n} ' })).toEqual({
      action: 'split',
      every: 1,
      nameTemplate: '{name} {n}',
    });
    for (const nameTemplate of ['{name}', '../{n}', 'a/{n}', '{n}{page}', '{n']) {
      expect(pdfEditOf({ ...form, nameTemplate })).toBeUndefined();
    }
  });

  it('needs {name} in the part names when several files are split', () => {
    const form = { ...DEFAULT_PDF_FORM, action: 'split' as const, nameTemplate: 'page-{n}' };

    expect(pdfEditOf(form)).toBeDefined();
    expect(pdfEditOf(form, 2)).toBeUndefined();
    expect(pdfEditOf({ ...form, nameTemplate: '{name}-{n}' }, 2)).toBeDefined();
    expect(pdfEditOf({ ...form, nameTemplate: '' }, 2)).toBeDefined();
  });

  it('moves a file one place up', () => {
    expect(moveUp(['a', 'b', 'c'], 2)).toEqual(['a', 'c', 'b']);
    expect(moveUp(['a', 'b'], 0)).toEqual(['a', 'b']);
  });
});
