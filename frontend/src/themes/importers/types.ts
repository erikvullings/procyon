import type { CustomTheme, EditableColourToken } from '../custom-theme';
import type { SyntaxToken } from '../syntax-tokens';

/** What a foreign colour scheme actually says, before the rest is derived. */
export interface SchemeColours {
  readonly name?: string;
  readonly colours: Partial<Record<EditableColourToken, string>>;
  readonly syntax: Partial<Record<SyntaxToken, string>>;
  readonly cursor?: string;
  readonly selection?: string;
  /** Sixteen entries in ANSI order; missing ones are `undefined`. */
  readonly ansi: readonly (string | undefined)[];
}

export interface ImportResult {
  readonly theme: CustomTheme;
  /** Names of the tokens the file did not give, so were derived or taken from a built-in. */
  readonly guessed: readonly string[];
}

export class ThemeImportError extends Error {
  constructor(readonly reason: 'unreadable' | 'noColours') {
    super(reason);
    this.name = 'ThemeImportError';
  }
}
