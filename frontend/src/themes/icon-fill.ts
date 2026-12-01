import type { IconBackground } from '../components/icons';
import { contrastRatio, mixHex } from './contrast';

/** Non-text graphics need 3:1 against what they sit on (WCAG 1.4.11). */
export const ICON_MIN_CONTRAST = 3;

/** What one surface looks like to an icon: its colour, and the row text used when a fill fails. */
export interface IconSurface {
  readonly background: string;
  readonly fallback: string;
}

export type IconFillPalette = Readonly<Record<IconBackground, IconSurface>>;

/**
 * Derives the icon surfaces from a theme's resolved colours. Mirrors the row fills in
 * `theme.css`: the pane, a selected row (selection mixed 42% over the surface, as in
 * `.fm-selected-row`), and the cursor fill.
 */
export function iconFillPaletteFor(colours: Readonly<Record<string, string>>): IconFillPalette {
  const colour = (token: string): string => {
    const value = colours[token];
    if (value === undefined) throw new Error(`Theme has no ${token}`);
    return value;
  };
  const text = colour('--fm-text');
  const surface = colour('--fm-surface');
  return {
    pane: { background: surface, fallback: text },
    selected: {
      background: mixHex(colour('--fm-selection'), surface, 0.42),
      fallback: text,
    },
    cursor: {
      background: colour('--fm-cursor-row-background'),
      fallback: colour('--fm-cursor-row-text'),
    },
  };
}

let activePalette: IconFillPalette | undefined;

/** Installed by the theme on every change; `undefined` leaves plugin fills untouched. */
export function setIconFillPalette(palette: IconFillPalette | undefined): void {
  activePalette = palette;
}

export function currentIconFillPalette(): IconFillPalette | undefined {
  return activePalette;
}

/** Catppuccin draws most glyphs as `stroke` outlines, so both paint attributes are checked. */
const PAINT_ATTRIBUTE = /(fill|stroke)="(#(?:[\da-f]{3}|[\da-f]{6}))"/gi;

/** Keeps `fill` when it is legible on `surface`, otherwise uses the row text colour. */
export function legibleIconFill(fill: string, surface: IconSurface): string {
  return contrastRatio(fill, surface.background) >= ICON_MIN_CONTRAST ? fill : surface.fallback;
}

/**
 * Rewrites each hex `fill` and `stroke` attribute in sanitized icon markup so it is legible on
 * `surface`. Only hex paints change; `currentColor`, `none` and other paints are left alone. The markup
 * comes from `sanitizeSvgMarkup`, so the attribute values cannot carry anything but these hex
 * digits into the output.
 */
export function substituteIconFills(markup: string, surface: IconSurface): string {
  const resolved = new Map<string, string>();
  return markup.replace(PAINT_ATTRIBUTE, (_match: string, paint: string, colour: string) => {
    const key = colour.toLowerCase();
    let value = resolved.get(key);
    if (value === undefined) {
      value = legibleIconFill(key, surface);
      resolved.set(key, value);
    }
    return `${paint}="${value}"`;
  });
}
