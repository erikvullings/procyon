import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { EntrySummary, NoteBacklinks } from '../../models';
import { noteViewExtras } from './note-view-extras';
import type { NotesController } from './notes-controller';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const controller = {} as NotesController;

function entry(uri: string): EntrySummary {
  return { name: 'a.md', location: { providerId: 'mock', uri } } as EntrySummary;
}

describe('noteViewExtras', () => {
  it('saves pasted images only for a note the host places in the notes folder', async () => {
    const client = {
      getNoteBacklinks: vi.fn(
        async (location: { uri: string }): Promise<NoteBacklinks> => ({
          ...(location.uri.includes('/Notes/') ? { path: 'a.md' } : {}),
          backlinks: [],
          truncated: false,
        }),
      ),
      saveNoteAttachment: vi.fn(),
    };
    for (const [uri, attached] of [
      ['mock:///Notes/a.md', true],
      ['mock:///Elsewhere/a.md', false],
    ] as const) {
      const extras = () => noteViewExtras(client, controller, entry(uri), '1');
      expect(extras().onImage).toBeUndefined();
      m.mount(root, { view: () => m('div', extras().footer) });
      await vi.waitFor(() => expect(client.getNoteBacklinks).toHaveBeenCalled());
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(extras().onImage !== undefined).toBe(attached);
      m.mount(root, null);
      client.getNoteBacklinks.mockClear();
    }
  });
});
