import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { TauriCommandError } from '../api/client/tauri-command-error';
import { ApiError } from '../api/fetch-mutator';
import type { EnglishCatalogue } from './en';
import { en } from './en';
import {
  actionTitle,
  catalogues,
  DEFAULT_LOCALE,
  getLocale,
  LOCALES,
  loadedCatalogue,
  setLocale,
  t,
} from './index';
import { nl } from './nl';
import type { Locale, LocalisedCatalogue } from './types';

describe('i18n', () => {
  it('rejects unknown translation groups and keys at compile time', () => {
    const assertTypeSafety = () => {
      // @ts-expect-error unknown groups must not compile
      t('unknown', 'save');
      // @ts-expect-error unknown keys within a known group must not compile
      t('button', 'unknown');
    };
    expect(assertTypeSafety).toBeTypeOf('function');
  });

  it('rejects a locale catalogue with a missing key at compile time', () => {
    const { language: _language, ...settingsWithoutLanguage } = nl.settings;
    const assertCatalogueCompleteness = () => {
      const incomplete: LocalisedCatalogue<EnglishCatalogue> = {
        ...nl,
        // @ts-expect-error every English key is required in every locale catalogue
        settings: settingsWithoutLanguage,
      };
      return incomplete;
    };
    expect(assertCatalogueCompleteness).toBeTypeOf('function');
  });

  beforeEach(() => {
    setLocale(DEFAULT_LOCALE);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  describe('initial locale selection', () => {
    it('defaults to English', () => {
      expect(getLocale()).toBe('en');
    });

    it('serves English copy by default', () => {
      expect(t('settings', 'language')).toBe('Language');
    });
  });

  describe('runtime switching', () => {
    it.each(LOCALES)('localises the concept-search empty state in %s', (locale) => {
      setLocale(locale);
      expect(t('search', 'noMatches')).toBe(loadedCatalogue(locale).search.noMatches);
      if (locale !== 'en') {
        expect(t('search', 'noMatches')).not.toBe(loadedCatalogue('en').search.noMatches);
      }
    });

    it.each(LOCALES.filter((locale) => locale !== 'en'))(
      'localises the branch view and synchronized browsing action titles in %s',
      (locale) => {
        setLocale(locale);
        expect(actionTitle('core.branchView', 'Branch View')).not.toBe('Branch View');
        expect(actionTitle('core.syncBrowsing', 'Synchronized Browsing')).not.toBe(
          'Synchronized Browsing',
        );
      },
    );

    it.each(LOCALES)('localises both basket clipboard tooltips in %s', (locale) => {
      setLocale(locale);
      const basketTooltipKeys = [
        'selectAll',
        'deselectAll',
        'clear',
        'copyNames',
        'copyPaths',
      ] as const;
      for (const key of basketTooltipKeys) {
        expect(t('basket', key)).toBe(loadedCatalogue(locale).basket[key]);
      }
      expect(t('checksums', 'title')).toBe(loadedCatalogue(locale).checksums.title);
      expect(t('archiveCreate', 'createTitle')).toBe(
        loadedCatalogue(locale).archiveCreate.createTitle,
      );
      expect(t('button', 'delete')).toBe(loadedCatalogue(locale).button.delete);
      expect(t('operation', 'copy')).toBe(loadedCatalogue(locale).operation.copy);
      expect(t('operation', 'move')).toBe(loadedCatalogue(locale).operation.move);
      if (locale !== 'en') {
        expect(t('basket', 'copyNames')).not.toBe(loadedCatalogue('en').basket.copyNames);
        expect(t('basket', 'copyPaths')).not.toBe(loadedCatalogue('en').basket.copyPaths);
      }
    });

    it.each(LOCALES)('localises Gemma wording and media labels in %s', (locale) => {
      setLocale(locale);
      expect(t('semanticComponents', 'gemmaQualifiedName')).toBe('EmbeddingGemma 2');
      expect(t('semanticComponents', 'gemmaFreshLibraryExplanation')).toMatch(
        /dimension|dimension|dimensi|dimens|dimensió|wymiar/iu,
      );
      expect(t('semanticComponents', 'gemmaExistingSetup')).toBeTruthy();
      for (const key of [
        'gemmaMediaTitle',
        'gemmaMediaSave',
        'gemmaMediaConfirmRemoval',
        'gemmaMediaRemovingWarning',
        'gemmaMediaAddingHelp',
      ] as const) {
        expect(t('semanticLibrary', key).trim().length).toBeGreaterThan(0);
      }
      expect(t('semanticLibrary', 'pdfToolsEnabled').trim().length).toBeGreaterThan(0);
      expect(t('semanticLibrary', 'pdfToolsDisabled').trim().length).toBeGreaterThan(0);
      if (locale !== 'en') {
        expect(t('semanticLibrary', 'gemmaMediaSave')).not.toBe(
          loadedCatalogue('en').semanticLibrary.gemmaMediaSave,
        );
      }
    });

    it('uses the requested scanned-PDF enabled and disabled labels in English', () => {
      expect(loadedCatalogue('en').semanticLibrary.pdfToolsEnabled).toBe(
        'Make scanned PDFs searchable (enabled)',
      );
      expect(loadedCatalogue('en').semanticLibrary.pdfToolsDisabled).toBe(
        'Make scanned PDFs searchable (disabled)',
      );
    });

    it('switches to Dutch without a page reload', () => {
      setLocale('nl');
      expect(getLocale()).toBe('nl');
      expect(t('settings', 'language')).toBe('Taal');
    });

    it('switches back to English', () => {
      setLocale('nl');
      setLocale('en');
      expect(t('settings', 'language')).toBe('Language');
    });

    it.each([
      ['de', 'Sprache'],
      ['fr', 'Langue'],
      ['es', 'Idioma'],
      ['it', 'Lingua'],
      ['pt', 'Idioma'],
      ['pl', 'Język'],
    ] as const)('switches to %s', (locale, languageLabel) => {
      setLocale(locale);
      expect(getLocale()).toBe(locale);
      expect(t('settings', 'language')).toBe(languageLabel);
    });

    it.each([
      ['en', 'Semantic Search', 'High relevance', 'Medium relevance', 'Low relevance'],
      ['nl', 'Semantisch zoeken', 'Hoge relevantie', 'Gemiddelde relevantie', 'Lage relevantie'],
      ['de', 'Semantische Suche', 'Hohe Relevanz', 'Mittlere Relevanz', 'Geringe Relevanz'],
      [
        'fr',
        'Recherche sémantique',
        'Pertinence élevée',
        'Pertinence moyenne',
        'Pertinence faible',
      ],
      ['es', 'Búsqueda semántica', 'Relevancia alta', 'Relevancia media', 'Relevancia baja'],
      ['it', 'Ricerca semantica', 'Pertinenza alta', 'Pertinenza media', 'Pertinenza bassa'],
      ['pt', 'Pesquisa semântica', 'Relevância alta', 'Relevância média', 'Relevância baixa'],
      ['pl', 'Wyszukiwanie semantyczne', 'Wysoka trafność', 'Średnia trafność', 'Niska trafność'],
    ] as const)(
      'localises Semantic Search and its relevance labels in %s',
      (locale, title, high, medium, low) => {
        setLocale(locale);
        expect(t('knowledgeSearch', 'title')).toBe(title);
        expect(t('knowledgeSearch', 'resultRelevanceHigh')).toBe(high);
        expect(t('knowledgeSearch', 'resultRelevanceMedium')).toBe(medium);
        expect(t('knowledgeSearch', 'resultRelevanceLow')).toBe(low);
      },
    );

    it('updates the same translator object on every call', () => {
      const before = t('settings', 'language');
      setLocale('nl');
      const after = t('settings', 'language');
      expect(before).not.toBe(after);
      expect(before).toBe('Language');
      expect(after).toBe('Taal');
    });

    it('localises stable core action ids while preserving plugin-owned titles', () => {
      setLocale('nl');
      expect(actionTitle('core.copy', 'Copy')).toBe('Kopiëren');
      expect(actionTitle('core.compareDirectories', 'Compare Directories')).toBe(
        'Mappen vergelijken',
      );
      expect(actionTitle('core.sortByExtension', 'Sort by Extension')).toBe('Op extensie sorteren');
      expect(t('action', 'openExternally')).toBe('Extern openen');
      expect(t('action', 'externalEdit')).toBe('Extern bewerken');
      expect(actionTitle('plugin.example', 'Example action')).toBe('Example action');
    });
  });

  describe('interpolation', () => {
    it('substitutes named placeholders', () => {
      expect(t('shell', 'connectionName', { name: 'Home' })).toBe('Connection: Home');
    });

    it('substitutes in the second locale too', () => {
      setLocale('nl');
      expect(t('shell', 'connectionName', { name: 'Home' })).toBe('Verbinding: Home');
    });

    it('leaves unknown placeholders intact', () => {
      expect(t('shell', 'connectionName', {})).toBe('Connection: {name}');
    });
  });

  describe('pluralisation', () => {
    it('uses the exact count when present', () => {
      expect(t('shell', 'operationsCount', 1)).toBe('1 operation');
      expect(t('shell', 'operationsCount', 0)).toBe('No operations');
    });

    it('falls back to the n form', () => {
      expect(t('shell', 'operationsCount', 5)).toBe('5 operations');
    });

    it('pluralises operation item totals', () => {
      expect(t('operation', 'itemsProgress', 1)).toBe('1 item');
      expect(t('operation', 'itemsProgress', 2)).toBe('2 items');
    });
  });

  describe('missing-key behaviour', () => {
    it('degrades to the key name when both locales lack the key', () => {
      const translator = t as unknown as (group: string, key: string) => string;
      const result = translator('settings', 'doesNotExist');
      // In dev mode: conspicuous @@key@@, in production: bare key.
      expect(['doesNotExist', '@@settings.doesNotExist@@']).toContain(result);
    });

    it('falls back to the English value when the active locale lacks the key', () => {
      const full = JSON.parse(
        JSON.stringify(loadedCatalogue('nl')),
      ) as LocalisedCatalogue<EnglishCatalogue>;
      delete (full.settings as Record<string, unknown>).language;
      (catalogues as Record<Locale, unknown>).nl = full;
      setLocale('nl');
      try {
        expect(t('settings', 'language')).toBe('Language');
      } finally {
        (catalogues as Record<Locale, unknown>).nl = nl;
        setLocale('en');
      }
    });

    it('is conspicuous in development', () => {
      const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
      const translator = t as unknown as (group: string, key: string) => string;
      const result = translator('settings', 'totallyMissing');
      expect(['totallyMissing', '@@settings.totallyMissing@@', '@@totallyMissing@@']).toContain(
        result,
      );
      expect(result.length).toBeGreaterThan(0);
      expect(warn).toHaveBeenCalled();
    });
  });

  describe('VDOM-safe array output', () => {
    it('returns an array when using .arr', () => {
      const result = t.arr('shell', 'connectionName', { name: 'X' });
      expect(Array.isArray(result)).toBe(true);
      expect(result.some((part: unknown) => part === 'X')).toBe(true);
    });
  });

  describe('catalogue parity', () => {
    function keysOf(value: unknown, prefix = ''): string[] {
      if (typeof value === 'string') return [prefix];
      if (value === null || typeof value !== 'object') return [];
      return Object.entries(value).flatMap(([k, v]) => keysOf(v, prefix ? `${prefix}.${k}` : k));
    }

    it('every catalogue has the same key set as English', () => {
      const englishKeys = new Set(keysOf(loadedCatalogue('en')));
      for (const [locale, catalogue] of Object.entries(catalogues)) {
        if (locale === 'en') continue;
        const localeKeys = new Set(keysOf(catalogue));
        const missing = [...englishKeys].filter((k) => !localeKeys.has(k));
        const extra = [...localeKeys].filter((k) => !englishKeys.has(k));
        expect(missing, `${locale} is missing keys: ${missing.join(', ')}`).toEqual([]);
        expect(extra, `${locale} has extra keys: ${extra.join(', ')}`).toEqual([]);
      }
    });

    it('LOCALES covers every catalogue entry', () => {
      expect(LOCALES).toEqual(['en', 'nl', 'de', 'fr', 'es', 'it', 'pt', 'pl']);
    });

    it.each(LOCALES.filter((locale) => locale !== 'en'))(
      'localises the new Knowledge, summary, and activity copy in %s',
      (locale) => {
        const translated = loadedCatalogue(locale);
        expect(translated.knowledgeSearch.subjectsPlaceholder).not.toBe(
          loadedCatalogue('en').knowledgeSearch.subjectsPlaceholder,
        );
        expect(translated.knowledgeSearch.includeOnlyCurrentFolder).not.toBe(
          loadedCatalogue('en').knowledgeSearch.includeOnlyCurrentFolder,
        );
        for (const key of ['profileRequired', 'documentText', 'textPreviewLimit'] as const) {
          expect(translated.documentSummary[key]).not.toBe(
            loadedCatalogue('en').documentSummary[key],
          );
        }
        expect(translated.shell.indexingScannedOne).not.toBe(
          loadedCatalogue('en').shell.indexingScannedOne,
        );
        expect(translated.menu.cutText).not.toBe(loadedCatalogue('en').menu.cutText);
        setLocale(locale);
        expect(t('knowledgeSearch', 'includeOnlyCurrentFolder', { folder: 'A B' })).toContain(
          'A B',
        );
      },
    );
  });

  describe('component redraws on locale change', () => {
    let root: HTMLElement;

    beforeEach(() => {
      root = document.createElement('div');
      document.body.appendChild(root);
    });

    afterEach(() => {
      m.mount(root, null);
      root.remove();
    });

    it('redear renders translated labels in Dutch after setLocale', () => {
      const Comp = () => ({
        view: () => m('div', { 'data-test': 'translated' }, t('button', 'save')),
      });
      m.mount(root, Comp);
      m.redraw.sync();
      expect(root.querySelector('[data-test="translated"]')?.textContent).toBe('Save');

      setLocale('nl');
      m.redraw.sync();
      expect(root.querySelector('[data-test="translated"]')?.textContent).toBe('Opslaan');

      setLocale('en');
      m.redraw.sync();
      expect(root.querySelector('[data-test="translated"]')?.textContent).toBe('Save');
    });

    it('redraws interpolated strings on locale change', () => {
      const Comp = () => ({
        view: () =>
          m('div', { 'data-test': 'interpolated' }, t('shell', 'connectionName', { name: 'Home' })),
      });
      m.mount(root, Comp);
      m.redraw.sync();
      expect(root.querySelector('[data-test="interpolated"]')?.textContent).toBe(
        'Connection: Home',
      );

      setLocale('nl');
      m.redraw.sync();
      expect(root.querySelector('[data-test="interpolated"]')?.textContent).toBe(
        'Verbinding: Home',
      );

      setLocale('en');
    });
  });
});

describe('core action titles', () => {
  const source = readFileSync(
    join(
      dirname(fileURLToPath(import.meta.url)),
      '../../../crates/fm-application/src/settings/action.rs',
    ),
    'utf8',
  );
  const coreIds = [
    ...new Set([...source.matchAll(/"core\.([A-Za-z0-9]+)"/gu)].map((match) => match[1] as string)),
  ];

  it('finds the Rust core action registry ids', () => {
    expect(coreIds.length).toBeGreaterThan(40);
  });

  it.each(LOCALES)('localises every core action id in %s', (locale) => {
    const missing = coreIds.filter((id) => {
      const title = (loadedCatalogue(locale).action as Record<string, string | undefined>)[id];
      return title === undefined || title.trim().length === 0;
    });
    expect(missing, `core actions without an action.* title in ${locale}`).toEqual([]);
  });
});

describe('backend error localisation', () => {
  afterEach(() => setLocale(DEFAULT_LOCALE));

  it('localises ApiError and TauriCommandError messages by stable code', () => {
    setLocale('nl');
    const http = new ApiError(404, { code: 'notFound', message: 'resource not found' });
    const tauri = new TauriCommandError('cmd', 'permission denied', { code: 'permissionDenied' });
    expect(http.message).toBe(loadedCatalogue('nl').apiError.notFound);
    expect(tauri.message).toBe(loadedCatalogue('nl').apiError.permissionDenied);
    setLocale('de');
    expect(http.message).toBe(loadedCatalogue('de').apiError.notFound);
  });

  it('interpolates details and falls back to the backend message for unknown codes', () => {
    setLocale('fr');
    const mismatch = new ApiError(409, {
      code: 'hostKeyUnverified',
      message: 'host key SHA256:abc has not been verified yet',
      details: { fingerprint: 'SHA256:abc' },
    });
    expect(mismatch.message).toContain('SHA256:abc');
    const unknown = new ApiError(400, { code: 'invalidRequest', message: 'bad name' });
    // `invalidRequest` without a rejection reason wraps the backend text in a translated sentence.
    expect(unknown.message).toBe(
      loadedCatalogue('fr').apiError.invalidRequest.replace('{detail}', 'bad name'),
    );
    const reasoned = new ApiError(400, {
      code: 'invalidRequest',
      message: 'cannot edit a filesystem root',
      details: { reason: 'cannotEditRoot' },
    });
    expect(reasoned.message).toBe(loadedCatalogue('fr').rejectionReason.cannotEditRoot);
    expect(new ApiError(500, { code: 'brandNewCode', message: 'raw' }).message).toBe('raw');
  });

  it('has an apiError entry for every ApplicationErrorCode', () => {
    const source = readFileSync(
      join(
        dirname(fileURLToPath(import.meta.url)),
        '../../../crates/fm-transport-dto/src/error.rs',
      ),
      'utf8',
    );
    const enumBody = /pub enum ApplicationErrorCode \{([\s\S]*?)\n\}/u.exec(source)?.[1] ?? '';
    const codes = [...enumBody.matchAll(/^ {4}([A-Z][A-Za-z]+),/gmu)].map((match) =>
      (match[1] as string).replace(/^./u, (c) => c.toLowerCase()),
    );
    expect(codes.length).toBeGreaterThan(10);
    const missing = codes.filter((code) => !Object.hasOwn(en.apiError, code));
    expect(missing).toEqual([]);
  });
});

describe('plural forms', () => {
  it('fills in the count in an exact form too', () => {
    setLocale('en');
    expect(t('a11y', 'moreUpdates', 1)).toBe('1 more update');
    expect(t('a11y', 'moreUpdates', 3)).toBe('3 more updates');
  });
});
