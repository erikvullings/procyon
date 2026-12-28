import { describe, expect, it, vi } from 'vitest';
import type { Location, NoteRenamePreview, Operation } from '../../models';
import type { OperationsController } from '../operations/operations-controller';
import { withNoteLinkUpdates } from './note-link-updates';
import { createNoteTools, type NoteToolsClient } from './note-tools';
import { INITIAL_NOTES_STATE, localDate, type NotesState, noteLocation } from './notes-state';

const ROOT: Location = { providerId: 'mock', uri: 'mock:///Notes' };
const FROM = noteLocation(ROOT, 'old.md');
const TO = noteLocation(ROOT, 'new name.md');
const OPERATION = { id: 'op-1' } as unknown as Operation;

const PREVIEW: NoteRenamePreview = {
  fromPath: 'old.md',
  toPath: 'new name.md',
  changes: [{ path: 'b.md', lines: [{ line: 0, before: '[[old]]', after: '[[new name]]' }] }],
  token: 't1',
};

function harness(preview: NoteRenamePreview | Error = PREVIEW, hasWindow = false) {
  let state: NotesState = INITIAL_NOTES_STATE;
  const toasts: string[] = [];
  const opened: Location[] = [];
  const client = {
    getNotesSetup: vi.fn(async () => ({ root: ROOT, rootExists: true })),
    previewNoteRename: vi.fn(async () => {
      if (preview instanceof Error) throw preview;
      return preview;
    }),
    renameNote: vi.fn(async () => OPERATION),
    openDailyNote: vi.fn(async (date: string) => ({
      location: noteLocation(ROOT, `daily/${date}.md`),
      path: `daily/${date}.md`,
      created: true,
    })),
    captureNote: vi.fn(async () => ({ location: FROM, path: 'inbox.md', created: false })),
    openQuickCapture: vi.fn(async () => hasWindow),
  };
  const setUp = vi.fn(async () => undefined);
  const tools = createNoteTools(
    {
      state: () => ({ client: client as unknown as NoteToolsClient, notes: state }),
      setState: (next) => {
        state = next;
      },
      toast: (message) => toasts.push(message),
      redraw: () => undefined,
      openNote: async (location) => {
        opened.push(location);
      },
    },
    setUp,
  );
  return { tools, client, setUp, toasts, opened, state: () => state };
}

describe('daily note and quick capture', () => {
  it("opens today's note for the person's own date", async () => {
    const { tools, client, opened } = harness();
    await tools.openToday();
    expect(client.openDailyNote).toHaveBeenCalledWith(localDate());
    expect(opened).toEqual([noteLocation(ROOT, `daily/${localDate()}.md`)]);
  });

  it('sets notes up first when there is no folder', async () => {
    const { tools, client, setUp } = harness();
    client.getNotesSetup.mockResolvedValue({ root: null, rootExists: false } as never);
    await tools.openToday();
    await tools.quickCapture();
    expect(setUp).toHaveBeenCalledTimes(2);
    expect(client.openDailyNote).not.toHaveBeenCalled();
  });

  it('captures through the dialog where the host has no window of its own', async () => {
    const { tools, client, state, toasts } = harness();
    await tools.quickCapture();
    tools.setCaptureText('buy milk');
    await tools.saveCapture();
    expect(client.captureNote).toHaveBeenCalledWith('buy milk', localDate());
    expect(state().phase).toBe('closed');
    expect(toasts).toHaveLength(1);
  });

  it('shows no dialog when the host opened its window', async () => {
    const { tools, state } = harness(PREVIEW, true);
    await tools.quickCapture();
    expect(state().phase).toBe('closed');
  });
});

describe('renaming a note', () => {
  it('previews the changes and applies exactly that preview', async () => {
    const { tools, client, state } = harness();
    await tools.openRename(FROM, 'old.md');
    tools.setRenameName('new name');
    await tools.previewRename();
    expect(client.previewNoteRename).toHaveBeenCalledWith(FROM, TO);
    expect(client.renameNote).not.toHaveBeenCalled();
    await tools.confirmRename();
    expect(client.renameNote).toHaveBeenCalledWith(FROM, TO, 't1');
    expect(state().phase).toBe('closed');
  });

  it('drops a preview when the name changes', async () => {
    const { tools, state } = harness();
    await tools.openRename(FROM, 'old.md');
    await tools.previewRename();
    tools.setRenameName('other');
    expect(state()).toMatchObject({ phase: 'rename', preview: undefined });
  });

  it('keeps the dialog with a fresh preview when the notes changed', async () => {
    const { tools, client, state } = harness();
    client.renameNote.mockRejectedValueOnce(new Error('notes changed'));
    await tools.openRename(FROM, 'old.md');
    await tools.previewRename();
    await tools.confirmRename();
    expect(client.previewNoteRename).toHaveBeenCalledTimes(2);
    expect(state()).toMatchObject({ phase: 'rename', busy: false, error: 'notes changed' });
  });

  it.each([
    ['update', { kind: 'done', operation: OPERATION }],
    ['plain', { kind: 'plain' }],
    ['cancel', { kind: 'done', operation: undefined }],
  ])('offers a link update: %s', async (choice, expected) => {
    const { tools, state } = harness();
    const offer = tools.offerLinkUpdate(FROM, TO);
    await vi.waitFor(() => expect(state().phase).toBe('rename'));
    if (choice === 'update') await tools.confirmRename();
    else if (choice === 'plain') tools.renamePlain();
    else tools.cancelRename();
    await expect(offer).resolves.toEqual(expected);
  });

  it('asks nothing when no link changes or the file is not in the notes folder', async () => {
    const unchanged = harness({ ...PREVIEW, changes: [] });
    await expect(unchanged.tools.offerLinkUpdate(FROM, TO)).resolves.toEqual({ kind: 'plain' });
    const outside = harness(new Error('not available'));
    await expect(outside.tools.offerLinkUpdate(FROM, TO)).resolves.toEqual({ kind: 'plain' });
  });
});

describe('withNoteLinkUpdates', () => {
  function delegate() {
    return {
      rename: vi.fn(async () => OPERATION),
      move: vi.fn(async () => OPERATION),
    };
  }

  it('offers for one note that is renamed or moved, and nothing else', async () => {
    const inner = delegate();
    const offer = vi.fn(async () => ({ kind: 'plain' as const }));
    const ops = withNoteLinkUpdates(inner as unknown as OperationsController, offer);
    const folder = noteLocation(ROOT, 'sub');

    await ops.rename(FROM, TO);
    await ops.move([FROM], folder);
    expect(offer.mock.calls).toEqual([
      [FROM, TO],
      [FROM, noteLocation(ROOT, 'sub/old.md')],
    ]);
    await ops.move([FROM, TO], folder);
    await ops.rename(noteLocation(ROOT, 'a.png'), noteLocation(ROOT, 'b.png'));
    expect(offer).toHaveBeenCalledTimes(2);
    expect(inner.rename).toHaveBeenCalledTimes(2);
    expect(inner.move).toHaveBeenCalledTimes(2);
  });

  it('starts nothing else when the offer was handled or cancelled', async () => {
    const inner = delegate();
    const ops = withNoteLinkUpdates(inner as unknown as OperationsController, async () => ({
      kind: 'done',
      operation: undefined,
    }));
    await expect(ops.rename(FROM, TO)).resolves.toBeUndefined();
    expect(inner.rename).not.toHaveBeenCalled();
  });
});
