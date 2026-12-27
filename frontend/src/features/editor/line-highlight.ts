/**
 * Highlights single lines of code outside CodeMirror (diff rows, assistant code blocks), with
 * the same language parsers as the editor. A line is parsed on its own, so a construct spanning
 * lines (a block comment) is only coloured where the line shows it.
 */
import { Language, LanguageSupport } from '@codemirror/language';
import { highlightTree } from '@lezer/highlight';
import m from 'mithril';
import { syntaxTokenOf, tokenHighlighter } from '../../themes/highlight-style';
import type { SyntaxToken } from '../../themes/syntax-tokens';
import { type EditableLanguage, loadedLanguage, loadLanguage } from './editor-language';

export interface TokenSpan {
  readonly text: string;
  readonly token?: SyntaxToken;
}

/** Longer lines stay plain: minified files would stall the view. */
const MAX_HIGHLIGHTED_LINE = 2000;

/** The parser, or `undefined` while it loads; the view is redrawn once it has. */
function languageFor(name: EditableLanguage): Language | undefined {
  const extension = loadedLanguage(name);
  if (extension === undefined) {
    void loadLanguage(name).then(
      () => m.redraw(),
      () => {},
    );
    return undefined;
  }
  if (extension instanceof Language) return extension;
  return extension instanceof LanguageSupport ? extension.language : undefined;
}

/** Splits `line` into spans whose texts concatenate back to it. */
export function highlightLine(line: string, language: EditableLanguage): readonly TokenSpan[] {
  const parser = line.length > MAX_HIGHLIGHTED_LINE ? undefined : languageFor(language)?.parser;
  if (parser === undefined) return line === '' ? [] : [{ text: line }];
  const spans: TokenSpan[] = [];
  let done = 0;
  highlightTree(parser.parse(line), tokenHighlighter, (from, to, classes) => {
    if (from > done) spans.push({ text: line.slice(done, from) });
    const token = syntaxTokenOf(classes);
    const text = line.slice(from, to);
    spans.push(token === undefined ? { text } : { text, token });
    done = to;
  });
  if (done < line.length) spans.push({ text: line.slice(done) });
  return spans;
}
