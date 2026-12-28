import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { publishActiveTheme } from '../../themes/active-theme';
import { THEMES } from '../../themes/theme-registry';
import { CodeMirrorEditor } from './code-mirror-editor';
import { loadLanguage } from './editor-language';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('CodeMirrorEditor', () => {
  it('stays DOM-editable (selectable) in read-only mode, even though edits are blocked', () => {
    m.mount(root, { view: () => m(CodeMirrorEditor, { content: 'hello world', readOnly: true }) });
    const content = root.querySelector('.cm-content');
    // `EditorView.editable` must stay true even for the read-only viewer - false would make
    // `.cm-content` non-contenteditable, which silently defeats the app's CSS `user-select: text`
    // override and makes the viewed text impossible to select/copy with the mouse (the actual bug
    // this guards against). Blocking edits is `EditorState.readOnly`'s job, not `editable`'s.
    expect(content?.getAttribute('contenteditable')).toBe('true');
  });

  it('recolours an open editor when the theme changes, without a redraw', async () => {
    await loadLanguage('javascript');
    m.mount(root, {
      view: () => m(CodeMirrorEditor, { content: 'const a = 1;', language: 'javascript' }),
    });
    const keywordClass = () => root.querySelector('.cm-line span')?.className;
    publishActiveTheme(THEMES.light);
    const light = keywordClass();
    publishActiveTheme(THEMES.dracula);
    expect(keywordClass()).not.toBe(light);
    publishActiveTheme(THEMES.light);
    expect(keywordClass()).toBe(light);
  });

  it('is DOM-editable in normal (non-read-only) mode too', () => {
    m.mount(root, { view: () => m(CodeMirrorEditor, { content: 'hello world' }) });
    const content = root.querySelector('.cm-content');
    expect(content?.getAttribute('contenteditable')).toBe('true');
  });

  it('uses the app selection color even when the editor is focused', () => {
    m.mount(root, { view: () => m(CodeMirrorEditor, { content: 'sites:\n  devices:' }) });
    const focusedSelectionRules = Array.from(document.styleSheets).flatMap((sheet) =>
      Array.from(sheet.cssRules)
        .filter(
          (rule): rule is CSSStyleRule =>
            rule instanceof CSSStyleRule &&
            rule.selectorText.includes(
              '.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground',
            ),
        )
        .map((rule) => rule.style.backgroundColor),
    );
    expect(focusedSelectionRules).toContain('var(--fm-editor-selection)');
  });

  it('opens its own find panel on Mod-F by default', () => {
    m.mount(root, { view: () => m(CodeMirrorEditor, { content: 'hello world' }) });
    const content = root.querySelector('.cm-content') as HTMLElement;
    content.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true, cancelable: true }),
    );
    expect(root.querySelector('.cm-panel.cm-search')).not.toBeNull();
  });

  it('redirects Mod-F to onFindShortcut instead of opening its own panel when disabled', () => {
    const onFindShortcut = vi.fn();
    m.mount(root, {
      view: () =>
        m(CodeMirrorEditor, {
          content: 'hello world',
          readOnly: true,
          enableBuiltInSearch: false,
          onFindShortcut,
        }),
    });
    const content = root.querySelector('.cm-content') as HTMLElement;
    content.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true, cancelable: true }),
    );
    expect(root.querySelector('.cm-panel.cm-search')).toBeNull();
    expect(onFindShortcut).toHaveBeenCalledOnce();
  });
});

describe('CodeMirrorEditor styles', () => {
  it('adds no style rules on a redraw', () => {
    const root = document.createElement('div');
    document.body.append(root);
    const rules = () =>
      [...document.querySelectorAll('style')].reduce(
        (total, style) => total + (style.textContent?.length ?? 0),
        0,
      );
    m.render(root, m(CodeMirrorEditor, { content: 'a' }));
    const before = rules();
    m.render(root, m(CodeMirrorEditor, { content: 'b' }));
    m.render(root, m(CodeMirrorEditor, { content: 'c' }));
    expect(rules()).toBe(before);
    m.render(root, []);
    root.remove();
  });
});

describe('pasting an image', () => {
  // jsdom has no layout; CodeMirror measures text after the insert.
  beforeEach(() => {
    Range.prototype.getClientRects = () => [] as unknown as DOMRectList;
  });
  afterEach(() => {
    delete (Range.prototype as { getClientRects?: unknown }).getClientRects;
  });

  function paste(text: string, files: readonly File[]): void {
    const event = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(event, 'clipboardData', {
      value: { files, getData: () => text, items: [] },
    });
    root.querySelector('.cm-content')?.dispatchEvent(event);
  }

  it('saves the image and inserts its link; text on the clipboard wins', async () => {
    const changes: string[] = [];
    const onImage = vi.fn(async () => '![](attachments/a.png)');
    m.mount(root, {
      view: () =>
        m(CodeMirrorEditor, {
          content: 'x',
          onImage,
          onChange: (content) => changes.push(content),
        }),
    });
    const image = new File([new Uint8Array([1])], 'a.png', { type: 'image/png' });

    paste('words', [image]);
    expect(onImage).not.toHaveBeenCalled();

    changes.length = 0;
    paste('', [image]);
    await vi.waitFor(() => expect(changes.at(-1)).toContain('![](attachments/a.png)'));
    expect(onImage).toHaveBeenCalledWith(image);
  });
});
