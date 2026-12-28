import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Location, NoteBacklinks } from '../../models';
import { BacklinksPanel } from './backlinks-panel';
import { noteImageSaver } from './note-images';

const NOTE: Location = { providerId: 'mock', uri: 'mock:///Notes/a.md' };
const LINKING: Location = { providerId: 'mock', uri: 'mock:///Notes/b.md' };

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('BacklinksPanel', () => {
  it('lists linking notes, reloads after a save and renders nothing outside the notes', async () => {
    let result: NoteBacklinks = {
      path: 'a.md',
      backlinks: [{ location: LINKING, path: 'b.md', title: 'B', snippet: 'see [[a]]', line: 0 }],
      truncated: false,
    };
    const client = { getNoteBacklinks: vi.fn(async () => result) };
    const onOpen = vi.fn();
    let version = '1';
    m.mount(root, {
      view: () => m(BacklinksPanel, { client, location: NOTE, version, onOpen, onRename: vi.fn() }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('see [[a]]'));
    root.querySelector<HTMLButtonElement>('.fm-notes-backlink')?.click();
    expect(onOpen).toHaveBeenCalledWith(LINKING);

    result = { backlinks: [], truncated: false };
    version = '2';
    m.redraw.sync();
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(root.querySelector('.fm-notes-backlinks')).toBeNull();
    });
    expect(client.getNoteBacklinks).toHaveBeenCalledTimes(2);
  });
});

describe('noteImageSaver', () => {
  it('sends the image as base64 and returns the Markdown to insert', async () => {
    const client = {
      saveNoteAttachment: vi.fn(async () => ({ location: LINKING, markdown: '![](x.png)' })),
    };
    const save = noteImageSaver(client, NOTE, vi.fn());
    await expect(save(new File([new Uint8Array([1, 2, 3])], 'x.png'))).resolves.toBe('![](x.png)');
    expect(client.saveNoteAttachment).toHaveBeenCalledWith(NOTE, 'AQID');
  });

  it('reports a refusal and inserts nothing', async () => {
    const report = vi.fn();
    const save = noteImageSaver(
      {
        saveNoteAttachment: vi.fn(async () => {
          throw new Error('not in the notes folder');
        }),
      },
      NOTE,
      report,
    );
    await expect(save(new File([], 'x.png'))).resolves.toBeUndefined();
    expect(report).toHaveBeenCalledWith('not in the notes folder');
  });
});
