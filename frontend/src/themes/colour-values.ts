/** Normalising colours that come from stored or imported data. */
import { mixHex } from './contrast';

/**
 * `#rrggbb` for `#rgb`, `#rrggbb` and their alpha forms (blended over `backdrop`), with or without
 * the `#`; `undefined` for anything else, so no other CSS can reach a custom property.
 */
export function normaliseColour(value: unknown, backdrop = '#000000'): string | undefined {
  if (typeof value !== 'string') return undefined;
  const match = /^#?([\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i.exec(value.trim());
  const digits = match?.[1]?.toLowerCase();
  if (digits === undefined) return undefined;
  const full = digits.length <= 4 ? [...digits].map((digit) => digit + digit).join('') : digits;
  const colour = `#${full.slice(0, 6)}`;
  if (full.length === 6) return colour;
  return mixHex(colour, backdrop, Number.parseInt(full.slice(6), 16) / 255);
}
