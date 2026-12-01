import { describe, expect, it } from 'vitest';
import { contrastRatio, mixHex, parseHex } from './contrast';
import {
  ICON_MIN_CONTRAST,
  type IconSurface,
  iconFillPaletteFor,
  substituteIconFills,
} from './icon-fill';
import { THEMES } from './theme-registry';

const ALL_THEMES = Object.values(THEMES);

/** Fills used by the vendored Catppuccin icon set (see plugins/catppuccin-icons). */
const CATPPUCCIN_FILLS = [
  '#cdd6f4',
  '#fab387',
  '#89b4fa',
  '#f38ba8',
  '#f9e2af',
  '#7f849c',
  '#cba6f7',
  '#a6e3a1',
  '#74c7ec',
  '#89dceb',
  '#eba0ac',
  '#94e2d5',
  '#f5e0dc',
  '#f5c2e7',
  '#b4befe',
];

const YELLOW_SURFACE: IconSurface = { background: '#fabd2f', fallback: '#282828' };

describe('contrast helpers', () => {
  it('parses three- and six-digit hex', () => {
    expect(parseHex('#fff')).toEqual([255, 255, 255]);
    expect(parseHex('#1d1B19')).toEqual([29, 27, 25]);
    expect(() => parseHex('rgb(0 0 0)')).toThrow();
  });

  it('measures WCAG contrast from 1 to 21', () => {
    expect(contrastRatio('#000000', '#ffffff')).toBeCloseTo(21, 5);
    expect(contrastRatio('#ffffff', '#ffffff')).toBeCloseTo(1, 5);
  });

  it('mixes colours in sRGB like color-mix', () => {
    expect(mixHex('#000000', '#ffffff', 0.5)).toBe('#808080');
    expect(mixHex('#ffffff', '#000000', 1)).toBe('#ffffff');
  });
});

describe('substituteIconFills', () => {
  it('replaces a fill that is too faint on the surface with the row text colour', () => {
    const markup = '<path fill="#cdd6f4" d="M0 0"/>';
    expect(substituteIconFills(markup, YELLOW_SURFACE)).toBe('<path fill="#282828" d="M0 0"/>');
  });

  it('keeps a fill that already meets the minimum contrast', () => {
    const markup = '<path fill="#1d2330" d="M0 0"/>';
    expect(substituteIconFills(markup, YELLOW_SURFACE)).toBe(markup);
  });

  it('checks stroke colours as well as fills', () => {
    const markup = '<path fill="none" stroke="#cdd6f4" d="M0 0"/>';
    expect(substituteIconFills(markup, YELLOW_SURFACE)).toBe(
      '<path fill="none" stroke="#282828" d="M0 0"/>',
    );
  });

  it('leaves non-hex paints alone', () => {
    const markup = '<path fill="currentColor"/><path fill="none"/>';
    expect(substituteIconFills(markup, YELLOW_SURFACE)).toBe(markup);
  });

  it('treats hex case-insensitively', () => {
    expect(substituteIconFills('<path fill="#CDD6F4"/>', YELLOW_SURFACE)).toBe(
      '<path fill="#282828"/>',
    );
  });
});

describe('iconFillPaletteFor', () => {
  it('gives every theme a row text colour that reads on each icon surface', () => {
    for (const theme of ALL_THEMES) {
      const palette = iconFillPaletteFor(theme.colours);
      for (const [role, surface] of Object.entries(palette)) {
        expect(
          contrastRatio(surface.fallback, surface.background),
          `${theme.id} ${role}`,
        ).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it('leaves every Catppuccin fill legible on every surface of every theme', () => {
    for (const theme of ALL_THEMES) {
      const palette = iconFillPaletteFor(theme.colours);
      for (const [role, surface] of Object.entries(palette)) {
        for (const fill of CATPPUCCIN_FILLS) {
          const markup = substituteIconFills(`<path fill="${fill}"/>`, surface);
          const resolved = /fill="([^"]+)"/.exec(markup)?.[1] ?? '';
          expect(
            contrastRatio(resolved, surface.background),
            `${theme.id} ${role} ${fill}`,
          ).toBeGreaterThanOrEqual(ICON_MIN_CONTRAST);
        }
      }
    }
  });
});
