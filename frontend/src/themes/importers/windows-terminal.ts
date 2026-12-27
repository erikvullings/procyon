/** A Windows Terminal scheme object, or a settings file with a `schemes` array (first one). */
import { normaliseColour } from '../colour-values';
import { isRecord } from './jsonc';
import { type SchemeColours, ThemeImportError } from './types';

/** Windows Terminal calls magenta "purple". */
const ANSI_KEYS = [
  'black',
  'red',
  'green',
  'yellow',
  'blue',
  'purple',
  'cyan',
  'white',
  'brightBlack',
  'brightRed',
  'brightGreen',
  'brightYellow',
  'brightBlue',
  'brightPurple',
  'brightCyan',
  'brightWhite',
];

export function readWindowsTerminalScheme(json: unknown): SchemeColours {
  const scheme: unknown =
    isRecord(json) && Array.isArray(json.schemes) ? (json.schemes as unknown[])[0] : json;
  if (!isRecord(scheme)) throw new ThemeImportError('noColours');
  const background = normaliseColour(scheme.background);
  const foreground = normaliseColour(scheme.foreground);
  const cursor = normaliseColour(scheme.cursorColor);
  const selection = normaliseColour(scheme.selectionBackground);
  return {
    ...(typeof scheme.name === 'string' ? { name: scheme.name } : {}),
    colours: {
      ...(background === undefined
        ? {}
        : { '--fm-background': background, '--fm-surface': background }),
      ...(foreground === undefined ? {} : { '--fm-text': foreground }),
      ...(selection === undefined
        ? {}
        : { '--fm-selection': selection, '--fm-editor-selection': selection }),
    },
    syntax: {},
    ...(cursor === undefined ? {} : { cursor }),
    ...(selection === undefined ? {} : { selection }),
    ansi: ANSI_KEYS.map((key) => normaliseColour(scheme[key])),
  };
}
