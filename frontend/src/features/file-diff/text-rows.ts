/** One aligned row of a text comparison, syntax coloured with the changed parts marked. */
import m from 'mithril';
import type { DiffRow, DiffSegment } from '../../models';
import { activeTheme } from '../../themes/active-theme';
import { type EditableLanguage, editableLanguageForExtension } from '../editor/editor-language';
import { highlightLine } from '../editor/line-highlight';
import { diffSpans } from './diff-spans';

/** Height of one diff row in pixels; fixed so the list can be virtualized. */
export const DIFF_ROW_HEIGHT = 20;

export interface SideLanguages {
  readonly left: EditableLanguage;
  readonly right: EditableLanguage;
}

export function languageOf(name: string): EditableLanguage {
  const dot = name.lastIndexOf('.');
  return editableLanguageForExtension(dot < 0 ? undefined : name.slice(dot + 1), name);
}

function textCell(
  text: string | null | undefined,
  segments: readonly DiffSegment[],
  side: 'left' | 'right',
  language: EditableLanguage,
): m.Children {
  if (text == null) return undefined;
  const { syntax } = activeTheme();
  return diffSpans(highlightLine(text, language), segments).map((span) => {
    const style = span.token === undefined ? {} : { style: { color: syntax[span.token] } };
    if (span.changed) return m(`mark.fm-diff-mark.fm-diff-mark-${side}`, style, span.text);
    return span.token === undefined ? span.text : m('span', style, span.text);
  });
}

/** The row, or an empty one of the same height while it is fetched. */
export function diffRow(
  row: DiffRow | undefined,
  index: number,
  languages: SideLanguages,
): m.Vnode {
  const style = { height: `${DIFF_ROW_HEIGHT}px` };
  if (row === undefined) return m('.fm-diff-row', { key: index, role: 'row', style });
  return m(`.fm-diff-row.fm-diff-${row.kind}`, { key: index, role: 'row', style }, [
    m('span.fm-diff-line', row.leftLine ?? ''),
    m(
      'span.fm-diff-text.fm-diff-text-left',
      textCell(row.leftText, row.leftSegments, 'left', languages.left),
    ),
    m('span.fm-diff-line', row.rightLine ?? ''),
    m(
      'span.fm-diff-text.fm-diff-text-right',
      textCell(row.rightText, row.rightSegments, 'right', languages.right),
    ),
  ]);
}
