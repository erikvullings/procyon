/** iTerm2 `.itermcolors`: a property list of colour dictionaries with components from 0 to 1. */
import type { SchemeColours } from './types';
import { ThemeImportError } from './types';

/** The key/value pairs of a plist `<dict>`. */
function entries(dict: Element): [string, Element][] {
  const children = [...dict.children];
  return children.flatMap((child, index): [string, Element][] => {
    const value = children[index + 1];
    return child.tagName === 'key' && value !== undefined ? [[child.textContent ?? '', value]] : [];
  });
}

function colourOf(dict: Element): string | undefined {
  const components = new Map(entries(dict).map(([key, value]) => [key, Number(value.textContent)]));
  const channels = ['Red', 'Green', 'Blue'].map((name) => components.get(`${name} Component`));
  if (channels.some((value) => value === undefined || !Number.isFinite(value))) return undefined;
  return `#${channels
    .map((value) =>
      Math.round(Math.min(1, Math.max(0, value ?? 0)) * 255)
        .toString(16)
        .padStart(2, '0'),
    )
    .join('')}`;
}

export function readItermColors(text: string): SchemeColours {
  const document = new DOMParser().parseFromString(text, 'application/xml');
  const root = document.querySelector('plist > dict');
  if (document.querySelector('parsererror') !== null || root === null) {
    throw new ThemeImportError('unreadable');
  }
  const colours = new Map(entries(root).map(([key, value]) => [key, colourOf(value)]));
  const background = colours.get('Background Color');
  const foreground = colours.get('Foreground Color');
  const link = colours.get('Link Color');
  const cursor = colours.get('Cursor Color');
  const selection = colours.get('Selection Color');
  return {
    colours: {
      ...(background === undefined
        ? {}
        : { '--fm-background': background, '--fm-surface': background }),
      ...(foreground === undefined ? {} : { '--fm-text': foreground }),
      ...(link === undefined ? {} : { '--fm-accent': link }),
      ...(selection === undefined
        ? {}
        : { '--fm-selection': selection, '--fm-editor-selection': selection }),
    },
    syntax: {},
    ...(cursor === undefined ? {} : { cursor }),
    ...(selection === undefined ? {} : { selection }),
    ansi: Array.from({ length: 16 }, (_, index) => colours.get(`Ansi ${index} Color`)),
  };
}
