/**
 * Lezer tag to syntax token mapping, shared by the CodeMirror views (editor, F3 text viewer) and
 * the plain-DOM and terminal highlighters (diff dialog, assistant code blocks).
 */
import { HighlightStyle } from '@codemirror/language';
import { type Highlighter, type Tag, tagHighlighter, tags } from '@lezer/highlight';
import { SYNTAX_TOKENS, type SyntaxPalette, type SyntaxToken } from './syntax-tokens';
import type { ThemeDefinition } from './theme-registry';

export const SYNTAX_TAGS: Readonly<Record<SyntaxToken, readonly Tag[]>> = {
  keyword: [
    tags.keyword,
    tags.controlKeyword,
    tags.definitionKeyword,
    tags.moduleKeyword,
    tags.operatorKeyword,
    tags.modifier,
    tags.self,
  ],
  type: [tags.typeName, tags.className, tags.namespace],
  function: [
    tags.function(tags.variableName),
    tags.function(tags.propertyName),
    tags.function(tags.definition(tags.variableName)),
    tags.standard(tags.variableName),
    tags.macroName,
  ],
  variable: [tags.variableName, tags.special(tags.variableName)],
  property: [tags.propertyName, tags.definition(tags.propertyName), tags.labelName],
  string: [tags.string, tags.character, tags.docString, tags.attributeValue],
  number: [tags.number, tags.integer, tags.float, tags.unit],
  constant: [tags.constant(tags.variableName), tags.bool, tags.null, tags.atom],
  comment: [tags.comment, tags.lineComment, tags.blockComment, tags.docComment],
  operator: [
    tags.operator,
    tags.derefOperator,
    tags.arithmeticOperator,
    tags.logicOperator,
    tags.compareOperator,
    tags.updateOperator,
    tags.definitionOperator,
  ],
  tag: [tags.tagName],
  attribute: [tags.attributeName],
  heading: [tags.heading],
  link: [tags.link, tags.url],
  regexp: [tags.regexp, tags.escape],
  meta: [tags.meta, tags.documentMeta, tags.annotation, tags.processingInstruction],
  invalid: [tags.invalid],
};

/** Gives each highlighted range its token name instead of a CSS class. */
export const tokenHighlighter: Highlighter = tagHighlighter(
  SYNTAX_TOKENS.map((token) => ({ tag: SYNTAX_TAGS[token], class: token })),
);

/** The token of a highlighter class string, which may carry several names. */
export function syntaxTokenOf(classes: string): SyntaxToken | undefined {
  const first = classes.split(' ')[0];
  return SYNTAX_TOKENS.find((token) => token === first);
}

// CodeMirror never unmounts a style module, so equal palettes must share one.
const styles = new Map<string, HighlightStyle>();

function buildStyle(syntax: SyntaxPalette): HighlightStyle {
  return HighlightStyle.define([
    ...SYNTAX_TOKENS.map((token) => ({
      tag: SYNTAX_TAGS[token],
      color: syntax[token],
      ...(token === 'link' ? { textDecoration: 'underline' } : {}),
      ...(token === 'heading' ? { fontWeight: 'bold' } : {}),
    })),
    { tag: tags.emphasis, fontStyle: 'italic' },
    { tag: tags.strong, fontWeight: 'bold' },
    { tag: tags.strikethrough, textDecoration: 'line-through' },
  ]);
}

export function highlightStyleFor(theme: ThemeDefinition): HighlightStyle {
  const key = SYNTAX_TOKENS.map((token) => theme.syntax[token]).join();
  let style = styles.get(key);
  if (style === undefined) {
    style = buildStyle(theme.syntax);
    styles.set(key, style);
  }
  return style;
}
