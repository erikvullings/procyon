import { describe, expect, it } from 'vitest';

import { mockCorpusThemes } from '../../api/client/mock-corpus-themes';
import type { RagScope } from '../../models';
import {
  cleanTitle,
  decodeEntities,
  exportFileName,
  folderIsEnrolled,
  folderName,
  isThemesStale as isStaleRejection,
  NO_THEME_COLOUR,
  percentText,
  pickPoint,
  provenanceLine,
  reflowPassage,
  scopeForRoots,
  themeColour,
  themeExportLabels,
  themeKeywordLabel,
  themesAreStale,
  topDocumentsForTheme,
  toScreen,
  validRootSelection,
} from './themes-model';

const GEOMETRY = { width: 220, height: 120, padding: 10 } as const;

describe('themes model', () => {
  it('gives every theme a distinct stable colour and "no theme" a neutral one', () => {
    const colours = Array.from({ length: 20 }, (_, theme) => themeColour(theme));
    expect(new Set(colours).size).toBe(20);
    expect(themeColour(3)).toBe(themeColour(3));
    expect(themeColour(null)).toBe(NO_THEME_COLOUR);
    expect(colours).not.toContain(NO_THEME_COLOUR);
  });

  it('flips y so that larger y is higher on the canvas and respects padding', () => {
    expect(toScreen({ x: -1, y: 1 }, GEOMETRY)).toEqual({ px: 10, py: 10 });
    expect(toScreen({ x: 1, y: -1 }, GEOMETRY)).toEqual({ px: 210, py: 110 });
    expect(toScreen({ x: 0, y: 0 }, GEOMETRY)).toEqual({ px: 110, py: 60 });
  });

  it('picks the nearest point inside the radius and nothing outside it', () => {
    const points = mockCorpusThemes([
      { key: 'source', op: 'eq', value: 'mock-source-a' },
    ]).mapPoints;
    const target = points[0];
    if (target === undefined) throw new Error('fixture has points');
    const screen = toScreen(target, GEOMETRY);
    expect(pickPoint(points, screen.px + 1, screen.py - 1, GEOMETRY, 6)).toBe(target);
    expect(pickPoint(points, -50, -50, GEOMETRY, 6)).toBeUndefined();
  });

  it('prefers the closer of two overlapping points', () => {
    const [first, second] = mockCorpusThemes().mapPoints;
    if (first === undefined || second === undefined) throw new Error('fixture has points');
    const near = { ...first, x: 0, y: 0 };
    const far = { ...second, x: 0.02, y: 0 };
    const centre = toScreen({ x: 0, y: 0 }, GEOMETRY);
    expect(pickPoint([far, near], centre.px, centre.py, GEOMETRY, 10)).toBe(near);
  });

  it('reads the line to open from text, code and JSONL provenance', () => {
    expect(provenanceLine('{"kind":"textLines","start_line":7,"end_line":9}')).toBe(7);
    expect(provenanceLine('{"kind":"exact","value":{"kind":"jsonlRecord","line":1042}}')).toBe(
      1042,
    );
    expect(
      provenanceLine(
        '{"kind":"span","first":{"kind":"jsonlRecord","line":5},"last":{"kind":"jsonlRecord","line":8}}',
      ),
    ).toBe(5);
    expect(provenanceLine('{"kind":"pdfBlock","page_number":3}')).toBeUndefined();
    expect(provenanceLine('not json')).toBeUndefined();
    expect(provenanceLine('{"kind":"jsonlRecord","line":0}')).toBeUndefined();
  });

  it('detects stale analyses only when the status revision differs', () => {
    const themes = mockCorpusThemes();
    expect(themesAreStale(themes, undefined)).toBe(false);
    expect(themesAreStale(themes, { indexRevision: themes.indexRevision })).toBe(false);
    expect(themesAreStale(themes, { indexRevision: 'other' })).toBe(true);
  });

  it('ranks the documents of a theme by contribution, including no-theme', () => {
    const { documentMixtures } = mockCorpusThemes();
    const harbour = topDocumentsForTheme(documentMixtures, 0, 5);
    expect(harbour.map((row) => row.title)).toEqual(['Port report.txt', 'Finance notes.txt']);
    expect(topDocumentsForTheme(documentMixtures, 0, 1)).toHaveLength(1);
    expect(topDocumentsForTheme(documentMixtures, null, 5).map((row) => row.title)).toEqual([
      'Archive notes.txt',
      'Music notes.txt',
      'Port report.txt',
    ]);
    expect(topDocumentsForTheme(documentMixtures, 99, 5)).toEqual([]);
  });

  it('lists the windows of one source as one document', () => {
    const [first] = mockCorpusThemes().documentMixtures;
    if (first === undefined) throw new Error('mock has mixtures');
    const window = (chunkCount: number, themeChunks: number) => ({
      ...first,
      sourceId: 'feed.jsonl',
      title: 'feed.jsonl',
      chunkCount,
      shares: [{ theme: 0, share: themeChunks / chunkCount, chunkCount: themeChunks }],
    });
    const rows = topDocumentsForTheme([window(10, 5), window(30, 5), window(10, 0)], 0, 5);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ sourceId: 'feed.jsonl', chunkCount: 10 });
    expect(rows[0]?.share).toBeCloseTo(0.2);
  });

  it('formats labels and percentages', () => {
    expect(themeKeywordLabel([{ term: 'a' }, { term: 'b' }, { term: 'c' }, { term: 'd' }])).toBe(
      'a, b, c',
    );
    expect(percentText(0.4167)).toBe('42%');
    expect(percentText(0.004)).toBe('<1%');
    expect(percentText(0)).toBe('0%');
  });

  it('recognises the stale-themes rejection and nothing else', () => {
    expect(isStaleRejection({ details: { reason: 'corpusThemesStale' } })).toBe(true);
    expect(isStaleRejection({ details: { reason: 'scopeEmpty' } })).toBe(false);
    expect(isStaleRejection(new Error('x'))).toBe(false);
    expect(isStaleRejection(null)).toBe(false);
  });
});

describe('display text helpers', () => {
  it('decodes percent-encoded titles and HTML entities', () => {
    expect(cleanTitle('multi%20problem%20families.pdf')).toBe('multi problem families.pdf');
    expect(cleanTitle('O&amp;O in perspectief')).toBe('O&O in perspectief');
    expect(cleanTitle('100%.pdf')).toBe('100%.pdf');
    expect(decodeEntities('a &lt;b&gt; &#39;c&#39;', true)).toBe("a &lt;b&gt; 'c'");
  });

  it('names a folder scope and checks it against enrolled roots', () => {
    expect(folderName('file:///Users/me/My%20Docs/triz/')).toBe('triz');
    const root = { location: { providerId: 'file', uri: 'file:///docs' }, recursive: true };
    expect(folderIsEnrolled({ providerId: 'file', uri: 'file:///docs/a/b' }, [root])).toBe(true);
    expect(folderIsEnrolled({ providerId: 'file', uri: 'file:///docs2' }, [root])).toBe(false);
    expect(
      folderIsEnrolled({ providerId: 'file', uri: 'file:///docs/a' }, [
        { ...root, recursive: false },
      ]),
    ).toBe(false);
  });
});

describe('reflowPassage', () => {
  it('joins hard-wrapped lines and rejoins hyphenation, keeping paragraphs', () => {
    expect(reflowPassage('risk and\nprotective well-\nbeing\n\nSecond paragraph')).toBe(
      'risk and protective well-being\n\nSecond paragraph',
    );
  });

  it('keeps list items on their own lines', () => {
    expect(reflowPassage('Intro\n- one\n- two')).toBe('Intro\n- one\n- two');
  });

  it('drops text-less bullets that the Markdown renderer would leak as placeholders', () => {
    expect(reflowPassage('abuse\n\n-\n\nnext')).toBe('abuse\n\nnext');
  });
});

describe('theme export helpers', () => {
  const NOW = new Date(2026, 10, 4, 9, 30);

  it('names the file after the format and the local date', () => {
    expect(exportFileName('markdown', NOW)).toBe('corpus-themes-2026-11-04.md');
    expect(exportFileName('docx', NOW)).toBe('corpus-themes-2026-11-04.docx');
    expect(exportFileName('skosTurtle', NOW)).toBe('corpus-themes-2026-11-04.ttl');
    expect(exportFileName('skosRdfXml', NOW)).toBe('corpus-themes-2026-11-04.rdf');
    expect(exportFileName('skosJsonLd', NOW)).toBe('corpus-themes-2026-11-04.jsonld');
    expect(exportFileName('markdown', NOW, 3)).toBe('corpus-theme-3-2026-11-04.md');
  });

  it('labels every theme as the list does, with a numbered fallback', () => {
    const themes = mockCorpusThemes();
    const labels = themeExportLabels(themes, (number) => `Theme ${number}`);
    expect(labels).toHaveLength(themes.themes.length);
    expect(labels[0]).toEqual({
      theme: themes.themes[0]?.id,
      label: themeKeywordLabel(themes.themes[0]?.keywords ?? []),
    });
    const bare = { ...themes, themes: [{ ...(themes.themes[0] as object), keywords: [] }] };
    expect(themeExportLabels(bare as never, (number) => `Theme ${number}`)[0]?.label).toMatch(
      /^Theme \d+$/u,
    );
  });

  const ROOTS = [{ rootId: 'a' }, { rootId: 'b' }, { rootId: 'c' }];

  it('keeps only remembered roots that still exist, defaulting to every root', () => {
    expect(validRootSelection(['b', 'gone'], ROOTS)).toEqual(['b']);
    expect(validRootSelection(['gone'], ROOTS)).toEqual(['a', 'b', 'c']);
    expect(validRootSelection([], ROOTS)).toEqual(['a', 'b', 'c']);
    expect(validRootSelection(['b'], [])).toEqual([]);
  });

  it('scopes to the whole library unless a strict subset of roots is chosen', () => {
    const library: RagScope = {
      kind: 'entireLibrary',
      workspaceId: 'w',
      label: 'Entire library',
      selectedFiles: [],
      semanticSourceIds: [],
      enrolledRootIds: [],
    };
    expect(scopeForRoots(library, ['a', 'b', 'c'], ROOTS, 'Selected folders')).toBe(library);
    expect(scopeForRoots(library, [], ROOTS, 'Selected folders')).toBe(library);
    const subset = scopeForRoots(library, ['c', 'a'], ROOTS, 'Selected folders');
    expect(subset).toEqual({
      ...library,
      kind: 'enrolledRoots',
      label: 'Selected folders',
      enrolledRootIds: ['a', 'c'],
    });
  });
});
