import {
  ensureSyntaxTree,
  foldable,
  foldEffect,
  foldedRanges,
  indentUnit,
  matchBrackets,
} from '@codemirror/language';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import m from 'mithril';
import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { CodeMirrorEditor, type CodeMirrorEditorAttrs } from './code-mirror-editor';
import { loadLanguage } from './editor-language';
import { resolveIndentation } from './indentation';

let root: HTMLElement;

beforeAll(async () => {
  await Promise.all([loadLanguage('python'), loadLanguage('json')]);
});

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function mount(attrs: () => CodeMirrorEditorAttrs): EditorView {
  m.mount(root, { view: () => m(CodeMirrorEditor, attrs()) });
  const view = EditorView.findFromDOM(root.querySelector('.cm-editor') as HTMLElement);
  if (view === null) throw new Error('no editor');
  return view;
}

/** What folding the line would hide. */
function foldedText(view: EditorView, line: number): string | undefined {
  const { from, to } = view.state.doc.line(line);
  const range = foldable(view.state, from, to);
  return range === null ? undefined : view.state.sliceDoc(range.from, range.to);
}

describe.each([
  ['python', 'def f(a):\n    return (a)\n', 1, '\n    return (a)\n', 5],
  ['json', '{\n  "a": [1]\n}\n', 1, '\n  "a": [1]\n', 0],
] as const)('a %s file', (language, content, line, folded, bracket) => {
  it('matches brackets and folds by structure', () => {
    const view = mount(() => ({ content, language }));
    ensureSyntaxTree(view.state, view.state.doc.length, 1000);
    expect(matchBrackets(view.state, bracket, 1)?.matched).toBe(true);
    expect(foldedText(view, line)).toBe(folded);
    expect(root.querySelector('.cm-foldGutter')).not.toBeNull();
  });
});

describe('editing aids', () => {
  it('applies the .editorconfig indentation', () => {
    const indentation = resolveIndentation('if (a) {\n    b();\n}\n', {
      indentStyle: 'space',
      indentSize: 2,
    });
    const view = mount(() => ({ content: '', indentation }));
    expect(view.state.facet(indentUnit)).toBe('  ');
  });

  it('allows several selections and leaves the read-only viewer bare', () => {
    expect(mount(() => ({ content: 'a' })).state.facet(EditorState.allowMultipleSelections)).toBe(
      true,
    );
    m.mount(root, null);
    mount(() => ({ content: 'a', readOnly: true }));
    expect(root.querySelector('.cm-foldGutter')).toBeNull();
  });

  it('marks whitespace only when asked to', () => {
    const preferences = { autoCloseBrackets: true, autocomplete: true, showWhitespace: false };
    mount(() => ({ content: 'a b', preferences }));
    expect(root.querySelector('.cm-highlightSpace')).toBeNull();
    m.mount(root, null);
    mount(() => ({ content: 'a b', preferences: { ...preferences, showWhitespace: true } }));
    expect(root.querySelector('.cm-highlightSpace')).not.toBeNull();
  });

  it('opens go to line on Mod-G, and keeps it open', () => {
    const view = mount(() => ({ content: 'a\nb' }));
    view.contentDOM.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'g', ctrlKey: true, bubbles: true, cancelable: true }),
    );
    // Any redraw of the app used to close the dialog again.
    m.redraw.sync();
    expect(root.querySelector('.cm-dialog')).not.toBeNull();
  });

  it('keeps the caret and folds when saving rewrites some lines', () => {
    let content = 'a  \nbb {\n  c\n}\n';
    const view = mount(() => ({ content }));
    view.dispatch({ selection: { anchor: 6 }, effects: foldEffect.of({ from: 8, to: 13 }) });
    const gutter = root.querySelector('.cm-foldGutter');
    content = 'a\nbb {\n  c\n}\n';
    m.redraw.sync();
    expect(view.state.doc.toString()).toBe(content);
    expect(view.state.selection.main.head).toBe(4);
    expect(foldedRanges(view.state).size).toBe(1);
    expect(root.querySelector('.cm-foldGutter')).toBe(gutter);
  });

  it('closes brackets as typed, unless turned off', () => {
    const typed = (autoCloseBrackets: boolean) => {
      m.mount(root, null);
      const preferences = { autoCloseBrackets, autocomplete: true, showWhitespace: true };
      const view = mount(() => ({ content: '', preferences }));
      const insert = () => view.state.update({ changes: { from: 0, insert: '(' } });
      const handled = view.state
        .facet(EditorView.inputHandler)
        .some((handler) => handler(view, 0, 0, '(', insert));
      return handled ? view.state.doc.toString() : '(';
    };
    expect(typed(true)).toBe('()');
    expect(typed(false)).toBe('(');
  });
});
