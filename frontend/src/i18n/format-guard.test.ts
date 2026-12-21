import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

/** Task 0529: numbers and dates shown to people go through `i18n/format.ts`. */
const SOURCE_ROOT = join(__dirname, '..');

/** Files whose `toFixed` is for a machine, not for a person, with the reason. */
const TECHNICAL: Readonly<Record<string, string>> = {
  'features/geo/track-format.ts': 'SVG path coordinates',
  'features/map/side-panel-width.ts': 'a CSS percentage',
  'features/semantic/themes-model.ts': 'a CSS colour',
  'features/preview/file-viewer.ts': 'GPS coordinates, which keep a decimal point',
  'features/preview/image-metadata-view.ts': 'GPS coordinates, which keep a decimal point',
  'features/image-map/image-map-panel.ts': 'GPS coordinates, which keep a decimal point',
  'api/client/mock-knowledge-search.ts': 'a fixture score, not shown',
};

function sourceFiles(directory: string): string[] {
  return readdirSync(directory).flatMap((name) => {
    const path = join(directory, name);
    if (statSync(path).isDirectory()) return name === 'generated' ? [] : sourceFiles(path);
    return path.endsWith('.ts') && !path.endsWith('.test.ts') ? [path] : [];
  });
}

describe('number and date formatting', () => {
  it('has no bare toFixed or toLocaleString() outside i18n/format.ts', () => {
    const offenders = sourceFiles(SOURCE_ROOT)
      .map((path) => relative(SOURCE_ROOT, path))
      .filter((file) => file !== 'i18n/format.ts' && !(file in TECHNICAL))
      .filter((file) =>
        /\.toFixed\(|\.toLocaleString\(\)/.test(readFileSync(join(SOURCE_ROOT, file), 'utf8')),
      );

    expect(offenders).toEqual([]);
  });

  it('lists only files that still use toFixed', () => {
    const stale = Object.keys(TECHNICAL).filter(
      (file) => !readFileSync(join(SOURCE_ROOT, file), 'utf8').includes('.toFixed('),
    );

    expect(stale).toEqual([]);
  });
});
