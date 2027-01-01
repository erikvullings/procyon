import m from 'mithril';
import { afterEach, describe, expect, it } from 'vitest';

import { NotesView } from './notes-view';
import { createNotesViewController, type NotesViewClient } from './notes-view-controller';

const folder = { providerId: 'local', uri: 'file:///notes' };
const location = { ...folder, uri: `${folder.uri}/a.md` };

describe('Notes view', () => {
  const root = document.createElement('div');

  afterEach(() => m.mount(root, null));

  it('lists the notes and shows the chosen one with its preview', async () => {
    const client = {
      getNotesSetup: () => Promise.resolve({ root: folder, rootExists: true }),
      listNotes: () => Promise.resolve({ notes: [{ location, path: 'a.md' }], truncated: false }),
      loadEditableFile: () => Promise.resolve({ content: '# Heading', revision: '1' }),
      getNoteBacklinks: () => Promise.resolve({ path: 'a.md', backlinks: [], truncated: false }),
    } as unknown as NotesViewClient;
    const controller = createNotesViewController({ client, redraw: () => {} });
    const view = () =>
      m(NotesView, {
        controller,
        client: client as never,
        onSetUp: () => {},
        onRename: () => {},
        onExternalLink: () => {},
        notify: () => {},
      });
    m.mount(root, { view });
    await controller.refresh();
    m.redraw.sync();

    await controller.open(location);
    m.redraw.sync();

    expect(root.querySelector('.fm-notes-list button')?.textContent).toBe('a');
    expect(root.querySelector('textarea')?.value).toBe('# Heading');
    expect(root.querySelector('.fm-notes-view-preview h1')?.textContent).toBe('Heading');
  });
});
