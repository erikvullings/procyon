import { ThemeImportError } from './types';

/** VS Code themes and Windows Terminal settings allow comments and trailing commas. */
export function parseJsonWithComments(text: string): unknown {
  // Strings are matched first, so `//` and `,}` inside them survive.
  const pattern = /("(?:\\.|[^"\\])*")|\/\/[^\n\r]*|\/\*[\s\S]*?\*\//g;
  const withoutComments = text.replace(
    pattern,
    (_match, string: string | undefined) => string ?? '',
  );
  const withoutCommas = withoutComments.replace(
    /("(?:\\.|[^"\\])*")|,(?=\s*[\]}])/g,
    (_match, string: string | undefined) => string ?? '',
  );
  try {
    return JSON.parse(withoutCommas.replace(/^\uFEFF/, ''));
  } catch {
    throw new ThemeImportError('unreadable');
  }
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
