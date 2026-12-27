import { openSearchPanel } from '@codemirror/search';
import { EditorView } from '@codemirror/view';
import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FileDiffResult, Location } from '../../models';
import { FileDiffDialog, type FileDiffRequest } from './file-diff-dialog';

const LEFT: Location = { providerId: 'local', uri: 'mock:///a.txt' };
const RIGHT: Location = { providerId: 'local', uri: 'mock:///b.txt' };
const request: FileDiffRequest = {
  left: { location: LEFT, name: 'a.txt' },
  right: { location: RIGHT, name: 'b.txt' },
};
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
let root: HTMLElement;

// jsdom measures no text; CodeMirror asks for it when it draws the selection.
Range.prototype.getClientRects = () => [] as unknown as DOMRectList;

afterEach(() => {
  m.mount(root, null);
  document.body.replaceChildren();
});

const result: FileDiffResult = {
  outcome: 'text',
  leftSize: 6,
  rightSize: 6,
  identical: false,
  sizeLimitBytes: 1,
  lineLimit: 1,
  rows: [],
  changeStarts: [],
  changeLengths: [],
  totalRows: 0,
};

async function openMerge(files: Record<string, string>) {
  const onClose = vi.fn();
  const loadEditableFile = vi.fn(async ({ location }: { location: Location }) => ({
    content: files[location.uri] ?? '',
    revision: `r-${location.uri}`,
    size: 6,
    encoding: 'windows-1252',
    lineEnding: 'crlf' as const,
    byteOrderMark: false,
  }));
  const saveEditableFile = vi.fn().mockResolvedValue({ revision: 'next' });
  const client = {
    diffFiles: vi.fn().mockResolvedValue(result),
    diffRows: vi.fn(),
    closeDiff: vi.fn(),
    readFileRange: vi.fn(),
    loadEditableFile,
    saveEditableFile,
  };
  root = document.createElement('div');
  document.body.append(root);
  let open: FileDiffRequest | undefined;
  m.mount(root, { view: () => m(FileDiffDialog, { request: open, client, onClose }) });
  const step = async () => {
    m.redraw.sync();
    await settle();
    m.redraw.sync();
  };
  await step();
  open = request;
  await step();
  await step();
  root.querySelector<HTMLButtonElement>('.fm-diff-mode')?.click();
  await step();
  await step();
  const click = async (selector: string) => {
    const button = root.querySelector<HTMLButtonElement>(selector);
    expect(button, selector).not.toBeNull();
    button?.click();
    await step();
  };
  const press = async (init: KeyboardEventInit) => {
    window.dispatchEvent(new KeyboardEvent('keydown', init));
    await step();
  };
  const text = (side: string) =>
    [...root.querySelectorAll(`[data-side=${side}] .cm-line`)].map((line) => line.textContent);
  return { click, press, text, saveEditableFile, onClose, step };
}

const files = { [LEFT.uri]: 'one\ntwo\nthree\n', [RIGHT.uri]: 'one\n2\nthree\n' };

describe('merge mode', () => {
  it('copies a hunk with its gutter button and saves it as the file was stored', async () => {
    const view = await openMerge(files);
    expect(view.text('right')).toEqual(['one', '2', 'three', '']);
    await view.click('[data-side=left] button.fm-merge-copy');
    expect(view.text('right')).toEqual(['one', 'two', 'three', '']);
    expect(root.querySelector('button.fm-merge-copy')).toBeNull();
    await view.click('[data-side=right] .fm-merge-save');
    expect(view.saveEditableFile).toHaveBeenCalledWith(
      expect.objectContaining({
        location: RIGHT,
        content: 'one\ntwo\nthree\n',
        encoding: 'windows-1252',
        lineEnding: 'crlf',
        expectedRevision: `r-${RIGHT.uri}`,
        overwriteConflict: false,
      }),
    );
  });

  it('copies the current hunk with Ctrl+Alt+Left and undoes it', async () => {
    const view = await openMerge(files);
    await view.press({ key: 'F7' });
    await view.press({ key: 'ArrowLeft', ctrlKey: true, altKey: true });
    expect(view.text('left')).toEqual(['one', '2', 'three', '']);
    await view.click('[data-side=left] .fm-merge-undo');
    expect(view.text('left')).toEqual(['one', 'two', 'three', '']);
  });

  it('asks before closing or leaving with unsaved edits', async () => {
    const view = await openMerge(files);
    await view.click('[data-side=left] button.fm-merge-copy');
    await view.press({ key: 'Escape' });
    expect(view.onClose).not.toHaveBeenCalled();
    await view.click('.fm-diff-guard-cancel');
    await view.click('.fm-diff-mode');
    expect(root.querySelector('.fm-diff-guard')).not.toBeNull();
    await view.click('.fm-diff-guard-discard');
    expect(root.querySelector('.fm-merge')).toBeNull();
    expect(view.saveEditableFile).not.toHaveBeenCalled();
  });

  it('keeps the dialog open when saving on close hits a change on disk', async () => {
    const view = await openMerge(files);
    view.saveEditableFile.mockRejectedValueOnce({ code: 'fileRevisionConflict' });
    await view.click('[data-side=left] button.fm-merge-copy');
    await view.press({ key: 'Escape' });
    await view.click('.fm-diff-guard-save');
    await view.step();
    expect(view.onClose).not.toHaveBeenCalled();
    expect(root.textContent).toContain('changed on disk');
  });

  it('leaves Escape to CodeMirror while it has something of its own to close', async () => {
    const view = await openMerge(files);
    await view.click('[data-side=left] button.fm-merge-copy');
    const editor = root.querySelector<HTMLElement>('[data-side=right] .cm-editor');
    const codeMirror = EditorView.findFromDOM(editor as HTMLElement) as EditorView;
    const pressEscape = async () => {
      codeMirror.contentDOM.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }),
      );
      await view.step();
    };

    openSearchPanel(codeMirror);
    await view.step();
    await pressEscape();
    expect(root.querySelector('.fm-diff-guard')).toBeNull();
    expect(editor?.querySelector('.cm-panel')).toBeNull();

    codeMirror.dispatch({ selection: { anchor: 0, head: 3 } });
    await pressEscape();
    expect(root.querySelector('.fm-diff-guard')).toBeNull();
    expect(codeMirror.state.selection.main.empty).toBe(true);

    await pressEscape();
    expect(root.querySelector('.fm-diff-guard')).not.toBeNull();
    expect(view.onClose).not.toHaveBeenCalled();
  });
});
