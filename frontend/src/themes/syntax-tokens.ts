/** The highlight roles every theme colours, in the order the theme editor lists them. */
export const SYNTAX_TOKENS = [
  'keyword',
  'type',
  'function',
  'variable',
  'property',
  'string',
  'number',
  'constant',
  'comment',
  'operator',
  'tag',
  'attribute',
  'heading',
  'link',
  'regexp',
  'meta',
  'invalid',
] as const;

export type SyntaxToken = (typeof SYNTAX_TOKENS)[number];

export type SyntaxPalette = Readonly<Record<SyntaxToken, string>>;

/** The sixteen ANSI colours in index order. */
export const ANSI_NAMES = [
  'black',
  'red',
  'green',
  'yellow',
  'blue',
  'magenta',
  'cyan',
  'white',
  'brightBlack',
  'brightRed',
  'brightGreen',
  'brightYellow',
  'brightBlue',
  'brightMagenta',
  'brightCyan',
  'brightWhite',
] as const;

export type AnsiName = (typeof ANSI_NAMES)[number];

export type AnsiColours = readonly [
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
  string,
];

export interface TerminalPalette {
  readonly foreground: string;
  readonly background: string;
  readonly cursor: string;
  readonly selection: string;
  readonly ansi: AnsiColours;
}
