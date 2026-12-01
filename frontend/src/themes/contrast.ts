/** WCAG contrast helpers for six- or three-digit hex colours (opaque sRGB). */

export type Rgb = readonly [red: number, green: number, blue: number];

/** Parses `#rgb` or `#rrggbb`; throws on anything else so a non-hex token fails loudly in tests. */
export function parseHex(hex: string): Rgb {
  const match = /^#([\da-f]{3}|[\da-f]{6})$/i.exec(hex);
  if (match === null) throw new Error(`Not a hex colour: ${hex}`);
  const digits = match[1] ?? '';
  const full = digits.length === 3 ? [...digits].map((digit) => digit + digit).join('') : digits;
  const channel = (offset: number) => Number.parseInt(full.slice(offset, offset + 2), 16);
  return [channel(0), channel(2), channel(4)];
}

function relativeLuminance([red, green, blue]: Rgb): number {
  const linear = (value: number) => {
    const scaled = value / 255;
    return scaled <= 0.03928 ? scaled / 12.92 : ((scaled + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
}

/** WCAG contrast ratio between two hex colours, from 1 to 21. */
export function contrastRatio(a: string, b: string): number {
  const luminances = [relativeLuminance(parseHex(a)), relativeLuminance(parseHex(b))];
  const lighter = Math.max(...luminances);
  const darker = Math.min(...luminances);
  return (lighter + 0.05) / (darker + 0.05);
}

/** Mixes `a` over `b` in gamma-encoded sRGB, matching `color-mix(in srgb, a weight, b)`. */
export function mixHex(a: string, b: string, weight: number): string {
  const first = parseHex(a);
  const second = parseHex(b);
  const channel = (index: number) =>
    Math.round((first[index] ?? 0) * weight + (second[index] ?? 0) * (1 - weight));
  return `#${[0, 1, 2].map((index) => channel(index).toString(16).padStart(2, '0')).join('')}`;
}
