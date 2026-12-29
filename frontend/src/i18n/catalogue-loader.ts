import type { EnglishCatalogue } from './en';
import { en } from './en';
import type { Locale, LocalisedCatalogue } from './types';

/** A complete catalogue for one locale, typed by the English shape. */
export type Catalogue = LocalisedCatalogue<EnglishCatalogue>;

/**
 * How each locale's catalogue is loaded. English is bundled with the app; every other locale is
 * its own chunk, fetched with `import()` the first time it is needed (task 0490). Adding a
 * language is one entry here and one in `types.ts`; the parity tests guard key coverage.
 */
const loaders: Readonly<Record<Locale, () => Promise<Catalogue>>> = {
  en: () => Promise.resolve(en),
  nl: () => import('./nl').then((module) => module.nl),
  de: () => import('./de').then((module) => module.de),
  fr: () => import('./fr').then((module) => module.fr),
  es: () => import('./es').then((module) => module.es),
  it: () => import('./it').then((module) => module.it),
  pt: () => import('./pt').then((module) => module.pt),
  pl: () => import('./pl').then((module) => module.pl),
};

/** Catalogues loaded so far. Only English is present until a locale is first selected. */
export const catalogues: Partial<Record<Locale, Catalogue>> = { en };

const pendingLoads = new Map<Locale, Promise<void>>();

/** The catalogue of a locale that has been loaded; throws until `loadLocale` has resolved. */
export function loadedCatalogue(locale: Locale): Catalogue {
  const catalogue = catalogues[locale];
  if (catalogue === undefined) {
    throw new Error(`Locale "${locale}" is not loaded; await loadLocale("${locale}") first.`);
  }
  return catalogue;
}

/** Fetches a locale's catalogue once; resolves immediately when it is already loaded. */
export function loadLocale(locale: Locale): Promise<void> {
  if (catalogues[locale] !== undefined) return Promise.resolve();
  let pending = pendingLoads.get(locale);
  if (pending === undefined) {
    pending = loaders[locale]()
      .then((catalogue) => {
        catalogues[locale] = catalogue;
      })
      .finally(() => {
        pendingLoads.delete(locale);
      });
    pendingLoads.set(locale, pending);
  }
  return pending;
}
