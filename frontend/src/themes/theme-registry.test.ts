import { readdirSync, readFileSync, readFileSync as readSource } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  applyThemeDefinition,
  FIXED_COLOURS,
  resolveTheme,
  THEME_IDS,
  THEMES,
} from './theme-registry';

const srcRoot = join(process.cwd(), 'src');

function sourceFiles(directory: string = srcRoot): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return entry.name === 'generated' ? [] : sourceFiles(path);
    return /\.(?:css|ts)$/.test(entry.name) && !/\.test\.ts$/.test(entry.name) ? [path] : [];
  });
}

/** Minimal stand-in for `HTMLElement.style` that records custom-property writes. */
function fakeRoot() {
  const properties = new Map<string, string>();
  const style = {
    colorScheme: '',
    setProperty(name: string, value: string) {
      properties.set(name, value);
    },
  };
  return { style, properties };
}

function captures(text: string, pattern: RegExp): string[] {
  return [...text.matchAll(pattern)].map((match) => match[1] ?? '');
}

describe('theme registry', () => {
  it('keeps the settings theme ids in step with the generated DTO', () => {
    const dto = readSource(join(srcRoot, 'api/generated/models/themeDto.ts'), 'utf8');
    const dtoIds = captures(dto, /^\s{2}(\w+): '\1',$/gm).filter((id) => id !== 'auto');
    expect([...THEME_IDS].sort()).toEqual(dtoIds.sort());
  });

  it('gives every theme a unique name and a light or dark base', () => {
    const names = Object.values(THEMES).map((theme) => theme.name);
    expect(new Set(names).size).toBe(names.length);
    for (const theme of Object.values(THEMES)) {
      expect(['light', 'dark']).toContain(theme.base);
    }
  });

  it('resolves auto from the system preference and named themes directly', () => {
    expect(resolveTheme('auto', true).id).toBe('dark');
    expect(resolveTheme('auto', false).id).toBe('light');
    expect(resolveTheme('dracula', false).id).toBe('dracula');
  });

  it('gives every theme a value for every colour token', () => {
    for (const theme of Object.values(THEMES)) {
      for (const [token, value] of Object.entries(theme.colours)) {
        expect(value, `${theme.id} ${token}`).not.toBe('');
      }
    }
  });

  it('paints the breadcrumb row like the selected tab in every theme', () => {
    for (const theme of Object.values(THEMES)) {
      expect(theme.colours['--fm-pane-breadcrumb-background'], theme.id).toBe(
        'var(--fm-surface-elevated)',
      );
    }
  });

  it('writes colour-scheme, colours, materialized mapping and fixed colours to the root', () => {
    const { style, properties } = fakeRoot();

    applyThemeDefinition(THEMES.dark, { style } as unknown as HTMLElement);

    expect(style.colorScheme).toBe('dark');
    expect(properties.get('--fm-background')).toBe('#11151a');
    expect(properties.get('--mm-button-text')).toBe('var(--fm-background)');
    expect(properties.get('--fm-theme-0')).toBe(FIXED_COLOURS['--fm-theme-0']);
    expect(properties.size).toBe(
      Object.keys(THEMES.dark.colours).length +
        Object.keys(THEMES.dark.materialized).length +
        Object.keys(FIXED_COLOURS).length,
    );
  });

  it('keeps the light mapping for mithril-materialized button text', () => {
    expect(THEMES.light.materialized['--mm-button-text']).toBe('var(--fm-surface)');
  });

  it('defines every var(--fm-*) reference used by the frontend', () => {
    const defined = new Set<string>();
    const used = new Set<string>();
    for (const file of sourceFiles()) {
      const text = readFileSync(file, 'utf8');
      for (const name of captures(text, /(--fm-[a-z0-9-]+)\s*:/g)) defined.add(name);
      for (const name of captures(text, /['"`](--fm-[a-z0-9-]+)['"`]/g)) defined.add(name);
      for (const name of captures(text, /var\(\s*(--fm-[a-z0-9-]+)/g)) used.add(name);
    }

    // A trailing hyphen marks a name built at runtime (e.g. `--fm-theme-${index}`).
    const undefinedTokens = [...used].filter(
      (token) => !token.endsWith('-') && !defined.has(token),
    );
    expect(undefinedTokens).toEqual([]);
  });

  it('keeps colour literals out of theme.css', () => {
    const themeCss = readFileSync(join(process.cwd(), 'src/themes/theme.css'), 'utf8');
    expect(themeCss).not.toMatch(/#[\da-f]{3,8}\b|\brgba?\(/i);
  });
});
