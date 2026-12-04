import { openSearchPanel, SearchQuery, search, setSearchQuery } from '@codemirror/search';
import { EditorState } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { afterEach, describe, expect, it } from 'vitest';

import { countMatches, FindPanel, openReplace } from './find-panel';

let view: EditorView | undefined;

function open(doc: string, readOnly = false): EditorView {
  const parent = document.createElement('div');
  document.body.appendChild(parent);
  view = new EditorView({
    parent,
    state: EditorState.create({
      doc,
      extensions: [
        search({ createPanel: (v) => new FindPanel(v) }),
        EditorState.readOnly.of(readOnly),
      ],
    }),
  });
  openSearchPanel(view);
  return view;
}

function type(editor: EditorView, text: string): void {
  editor.dispatch({ effects: setSearchQuery.of(new SearchQuery({ search: text })) });
}

const button = (label: string): HTMLButtonElement | null =>
  document.querySelector<HTMLButtonElement>(`.fm-find-panel button[aria-label^="${label}"]`);

afterEach(() => {
  view?.destroy();
  view = undefined;
  document.body.innerHTML = '';
});

describe('countMatches', () => {
  it('counts matches and reports which one the selection sits on', () => {
    const state = EditorState.create({
      doc: 'a b a b a',
      selection: { anchor: 6, head: 7 },
    });
    expect(countMatches(state, new SearchQuery({ search: 'b' }))).toEqual({
      total: 2,
      current: 2,
      capped: false,
    });
    expect(countMatches(state, new SearchQuery({ search: '' })).total).toBe(0);
    expect(countMatches(state, new SearchQuery({ search: '(', regexp: true })).total).toBe(0);
  });
});

describe('FindPanel', () => {
  it('has a find field with icon toggles, a replace field and a count, and no text buttons', () => {
    open('one two one');
    const panel = document.querySelector('.fm-find-panel');
    expect(panel?.querySelector('.fm-find-field input[name=search]')).not.toBeNull();
    expect(panel?.querySelector('.fm-find-status')).not.toBeNull();
    expect(button('Match case')?.getAttribute('aria-pressed')).toBe('false');
    expect(button('Match whole word')).not.toBeNull();
    expect(button('Use regular expression')).not.toBeNull();
    expect(panel?.querySelector('input[name=replace]')).not.toBeNull();
    for (const el of panel?.querySelectorAll('button') ?? []) {
      expect(el.textContent?.trim()).toBe('');
      expect(el.querySelector('svg')).not.toBeNull();
    }
  });

  it('disables previous, next, select-all and replace until something matches', () => {
    const editor = open('one two one');
    for (const label of ['Previous', 'Next', 'Select all', 'Replace']) {
      expect(button(label)?.disabled).toBe(true);
    }
    type(editor, 'one');
    for (const label of ['Previous', 'Next', 'Select all', 'Replace']) {
      expect(button(label)?.disabled).toBe(false);
    }
    expect(document.querySelector('.fm-find-status')?.textContent).toBe('0/2');
    type(editor, 'nothing');
    expect(document.querySelector('.fm-find-status')?.textContent).toBe('0/0');
    expect(button('Next')?.disabled).toBe(true);
  });

  it('toggling match case narrows the matches', () => {
    const editor = open('Foo foo');
    type(editor, 'foo');
    expect(document.querySelector('.fm-find-status')?.textContent).toBe('0/2');
    button('Match case')?.click();
    expect(button('Match case')?.getAttribute('aria-pressed')).toBe('true');
    expect(document.querySelector('.fm-find-status')?.textContent).toBe('0/1');
  });

  it('leaves out the replace row for a read-only document', () => {
    open('text', true);
    expect(document.querySelector('.fm-find-panel input[name=replace]')).toBeNull();
  });

  it('tabs from the search field to the replace field, skipping the toggles', () => {
    open('one two one');
    const focusable = [
      ...document.querySelectorAll<HTMLElement>('.fm-find-panel input, .fm-find-panel button'),
    ].filter((el) => el.tabIndex >= 0);
    expect(focusable[0]?.getAttribute('name')).toBe('search');
    expect(focusable[1]?.getAttribute('name')).toBe('replace');
    expect(button('Match case')?.tabIndex).toBe(-1);
  });

  it('openReplace focuses the replace field, or the search field when read-only', () => {
    const editor = open('text');
    openReplace(editor);
    expect((document.activeElement as HTMLInputElement).name).toBe('replace');
    editor.destroy();
    document.body.innerHTML = '';
    const readOnly = open('text', true);
    openReplace(readOnly);
    expect((document.activeElement as HTMLInputElement).name).toBe('search');
  });

  it('Cmd/Ctrl+Alt+C toggles match case from the search field', () => {
    open('Foo foo');
    const field = document.querySelector<HTMLInputElement>('input[name=search]');
    field?.dispatchEvent(
      new KeyboardEvent('keydown', {
        code: 'KeyC',
        key: 'ç',
        altKey: true,
        ctrlKey: true,
        bubbles: true,
        cancelable: true,
      }),
    );
    expect(button('Match case')?.getAttribute('aria-pressed')).toBe('true');
  });
});
