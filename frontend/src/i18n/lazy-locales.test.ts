import { beforeEach, describe, expect, it, vi } from 'vitest';
import { de } from './de';
import { nl } from './nl';

// The setup file preloads every locale; these tests need a fresh module with only English loaded.
async function freshIndex() {
  vi.resetModules();
  return import('./index');
}

describe('lazy locale catalogues', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('bundles only English at start', async () => {
    const index = await freshIndex();
    expect(index.catalogues.en).toBeDefined();
    expect(index.catalogues.nl).toBeUndefined();
    expect(index.catalogues.de).toBeUndefined();
  });

  it('refuses to read a locale that has not been loaded', async () => {
    const index = await freshIndex();
    expect(() => index.loadedCatalogue('de')).toThrow(/not loaded/);
  });

  it('loads a locale once and returns its catalogue', async () => {
    const index = await freshIndex();
    await index.loadLocale('de');
    await index.loadLocale('de');
    expect(index.loadedCatalogue('de')).toEqual(de);
  });

  it('switches to a locale selected before it finished loading', async () => {
    const index = await freshIndex();
    index.setLocale('nl');
    expect(index.getLocale()).toBe('en');
    await vi.waitFor(() => expect(index.getLocale()).toBe('nl'));
    expect(index.t('search', 'noMatches')).toBe(nl.search.noMatches);
  });

  it('keeps the latest choice when an earlier locale finishes loading last', async () => {
    const index = await freshIndex();
    index.setLocale('nl');
    index.setLocale('de');
    await vi.waitFor(() => expect(index.getLocale()).toBe('de'));
    await index.loadLocale('nl');
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(index.getLocale()).toBe('de');
  });

  it('starts in the locale remembered from the last session', async () => {
    localStorage.setItem('procyon.locale', 'de');
    const index = await freshIndex();
    await index.loadStartupLocale();
    expect(index.getLocale()).toBe('de');
    expect(index.t('search', 'noMatches')).toBe(de.search.noMatches);
  });

  it('starts in English when the remembered locale is not a known one', async () => {
    localStorage.setItem('procyon.locale', 'xx');
    const index = await freshIndex();
    await index.loadStartupLocale();
    expect(index.getLocale()).toBe('en');
  });

  it('remembers each locale it applies', async () => {
    const index = await freshIndex();
    await index.loadLocale('pl');
    index.setLocale('pl');
    expect(localStorage.getItem('procyon.locale')).toBe('pl');
  });
});
