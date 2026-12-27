/**
 * base16 YAML schemes (flat, or with a `palette:` map), mapped as the styling guide assigns the
 * sixteen slots: https://github.com/chriskempson/base16/blob/main/styling.md
 */
import { normaliseColour } from '../colour-values';
import type { SchemeColours } from './types';
import { ThemeImportError } from './types';

const ANSI_SLOTS = [
  '00',
  '08',
  '0B',
  '0A',
  '0D',
  '0E',
  '0C',
  '05',
  '03',
  '08',
  '0B',
  '0A',
  '0D',
  '0E',
  '0C',
  '07',
];

export function readBase16(text: string): SchemeColours {
  // Schemes are flat `key: "value"` lines; a YAML parser is not needed for them.
  const values = new Map<string, string>();
  for (const line of text.split(/\r?\n/)) {
    const match = /^\s*(\w+)\s*:\s*(?:"([^"]*)"|'([^']*)'|([^#]*?))\s*(?:#.*)?$/.exec(line);
    if (match === null) continue;
    values.set((match[1] ?? '').toLowerCase(), match[2] ?? match[3] ?? match[4] ?? '');
  }
  const slot = (number: string) => normaliseColour(values.get(`base${number.toLowerCase()}`));
  if (slot('00') === undefined || slot('05') === undefined) {
    throw new ThemeImportError('noColours');
  }
  const set = <T extends string>(pairs: readonly (readonly [T, string])[]) =>
    Object.fromEntries(
      pairs.flatMap(([key, number]) => {
        const colour = slot(number);
        return colour === undefined ? [] : [[key, colour]];
      }),
    ) as Partial<Record<T, string>>;
  const name = values.get('scheme') || values.get('name');
  const cursor = slot('05');
  const selection = slot('02');
  return {
    ...(name ? { name } : {}),
    colours: set([
      ['--fm-background', '00'],
      ['--fm-surface', '00'],
      ['--fm-surface-elevated', '01'],
      ['--fm-selection', '02'],
      ['--fm-editor-selection', '02'],
      ['--fm-border', '02'],
      ['--fm-text-muted', '04'],
      ['--fm-text', '05'],
      ['--fm-error', '08'],
      ['--fm-warning', '09'],
      ['--fm-success', '0B'],
      ['--fm-accent', '0D'],
    ]),
    syntax: set([
      ['keyword', '0E'],
      ['type', '0A'],
      ['function', '0D'],
      ['variable', '08'],
      ['property', '08'],
      ['string', '0B'],
      ['number', '09'],
      ['constant', '09'],
      ['comment', '03'],
      ['operator', '05'],
      ['tag', '08'],
      ['attribute', '09'],
      ['heading', '0D'],
      ['link', '0D'],
      ['regexp', '0C'],
      ['meta', '0F'],
      ['invalid', '08'],
    ]),
    ...(cursor === undefined ? {} : { cursor }),
    ...(selection === undefined ? {} : { selection }),
    ansi: ANSI_SLOTS.map(slot),
  };
}
