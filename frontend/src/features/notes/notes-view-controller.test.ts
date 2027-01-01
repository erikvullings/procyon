import { describe, expect, it, vi } from 'vitest';

import { createNotesViewController, type NotesViewClient } from './notes-view-controller';

const root = { providerId: 'local', uri: 'file:///notes' };
const note = (path: string) => ({ location: { ...root, uri: `${root.uri}/${path}` }, path });

function setup(overrides: Partial<NotesViewClient> = {}) {
  const files = new Map([
    [note('a.md').location.uri, 'A'],
    [note('sub/b.md').location.uri, 'B'],
  ]);
  const client: NotesViewClient = {
    getNotesSetup: () => Promise.resolve({ root, rootExists: true }),
    listNotes: () => Promise.resolve({ notes: [note('a.md'), note('sub/b.md')], truncated: false }),
    searchNotes: () => Promise.resolve({ strategy: 'text', hits: [] }),
    openDailyNote: () => Promise.resolve({ ...note('a.md'), created: false }),
    createFileWithContent: vi.fn((location, data) => {
      files.set(location.uri, atob(data));
      return Promise.resolve();
    }),
    loadEditableFile: ({ location }) =>
      Promise.resolve({
        content: files.get(location.uri) ?? '',
        revision: `r:${files.get(location.uri)}`,
        encoding: 'utf-8',
        lineEnding: 'crlf',
        byteOrderMark: false,
        size: 1,
      }),
    saveEditableFile: vi.fn(({ location, content, expectedRevision }) => {
      if (expectedRevision !== `r:${files.get(location.uri)}`)
        return Promise.reject(new Error('changed elsewhere'));
      files.set(location.uri, content);
      return Promise.resolve({ revision: `r:${content}`, size: 1, overwroteConflict: false });
    }),
    ...overrides,
  };
  return {
    controller: createNotesViewController({ client, redraw: () => {}, today: () => '2027-01-02' }),
    client,
    files,
  };
}

describe('notes view controller', () => {
  it('saves an edited note before showing another one', async () => {
    const { controller, client, files } = setup();
    await controller.refresh();
    await controller.open(note('a.md').location);
    controller.edit('A, edited');

    await controller.open(note('sub/b.md').location);

    expect(files.get(note('a.md').location.uri)).toBe('A, edited');
    expect(client.saveEditableFile).toHaveBeenCalledWith(
      expect.objectContaining({ lineEnding: 'crlf', overwriteConflict: false }),
    );
    expect(controller.state.selected?.path).toBe('sub/b.md');
  });

  it('keeps the edit on screen when it cannot be saved', async () => {
    const { controller, files } = setup();
    await controller.refresh();
    await controller.open(note('a.md').location);
    controller.edit('mine');
    files.set(note('a.md').location.uri, 'theirs');

    await controller.open(note('sub/b.md').location);

    expect(controller.state.selected).toMatchObject({ path: 'a.md', content: 'mine' });
    expect(controller.state.error).toBe('changed elsewhere');
    await controller.reload();
    expect(controller.state.selected).toMatchObject({ content: 'theirs' });
  });

  it('takes no typing while another note is on its way', async () => {
    const { controller } = setup();
    await controller.refresh();
    await controller.open(note('a.md').location);

    const opening = controller.open(note('sub/b.md').location);
    expect(controller.state.busy).toBe(true);
    await opening;

    expect(controller.state.busy).toBe(false);
  });

  it('keeps an edit that cannot be saved as a copy when the tab closes', async () => {
    const { controller, files } = setup();
    await controller.refresh();
    await controller.open(note('a.md').location);
    controller.edit('mine');
    files.set(note('a.md').location.uri, 'theirs');

    await expect(controller.dispose()).resolves.toBe('a (unsaved 2027-01-02).md');

    expect(files.get(note('a.md').location.uri)).toBe('theirs');
    expect(files.get(note('a%20(unsaved%202027-01-02).md').location.uri)).toBe('mine');
  });

  it('follows links that go up a folder', async () => {
    const { controller } = setup();
    await controller.refresh();
    await controller.open(note('sub/b.md').location);

    expect(controller.resolve('../a.md')).toEqual(note('a.md').location);
  });

  it('creates a note named after its title and opens it', async () => {
    const { controller, files } = setup();
    await controller.refresh();

    await controller.create('Meeting Notes');

    expect(files.get(note('meeting-notes.md').location.uri)).toBe('# Meeting Notes\n');
    expect(controller.state.selected?.path).toBe('meeting-notes.md');
  });
});
