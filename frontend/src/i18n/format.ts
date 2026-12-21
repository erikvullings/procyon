/**
 * The one place numbers, byte counts and timestamps are turned into text for people (task 0529),
 * in the language of the interface: `1,5 MiB` in German, `1.5 MiB` in English. UI code calls
 * these instead of `toFixed` or `toLocaleString()`, which ignore the chosen language
 * (`format-guard.test.ts` keeps it that way). Technical values (coordinates in a URL, SVG path
 * data, CSS numbers) are not for people and keep `toFixed`, marked `format-exempt`.
 */
import { getLocale } from './index';

const BYTE_UNITS = ['B', 'KiB', 'MiB', 'GiB', 'TiB'] as const;

/** A number with exactly `fractionDigits` decimals in the interface language. */
export function formatNumber(
  value: number,
  fractionDigits = 0,
  options: Intl.NumberFormatOptions = {},
): string {
  return new Intl.NumberFormat(getLocale(), {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
    ...options,
  }).format(value);
}

/** A byte count in binary units (`812 B`, `1.5 MiB`), one decimal at most, none for bytes. */
export function formatBytes(bytes: number): string {
  let scaled = bytes;
  let unit = 0;
  while (scaled >= 1024 && unit < BYTE_UNITS.length - 1) {
    scaled /= 1024;
    unit += 1;
  }
  const text = new Intl.NumberFormat(getLocale(), {
    maximumFractionDigits: unit === 0 ? 0 : 1,
  }).format(scaled);
  return `${text} ${BYTE_UNITS[unit]}`;
}

/** A date and time in the interface language. */
export function formatDateTime(value: Date | number | string): string {
  const date = value instanceof Date ? value : new Date(value);
  return new Intl.DateTimeFormat(getLocale(), { dateStyle: 'medium', timeStyle: 'medium' }).format(
    date,
  );
}
