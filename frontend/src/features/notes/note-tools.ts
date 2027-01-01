/**
 * The daily-use note actions (task 0531): today's note, quick capture, and renaming or moving a
 * note with its links. The backend does the writing; this drives the dialogs.
 */
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { errorText, t } from '../../i18n';
import type { Location, Operation } from '../../models';
import { isNoteName, localDate, type NotesState, noteLocation } from './notes-state';

export type NoteToolsClient = Pick<
  FileManagerClient,
  | 'getNotesSetup'
  | 'previewNoteRename'
  | 'renameNote'
  | 'openDailyNote'
  | 'captureNote'
  | 'openQuickCapture'
>;

export interface NoteToolsContext {
  state(): { readonly client: NoteToolsClient; readonly notes: NotesState };
  setState(state: NotesState): void;
  toast(message: string): void;
  redraw(): void;
  /** Opens a note in the editor. */
  openNote(location: Location): Promise<void>;
  /** A note was renamed with its links. */
  renamed?(from: Location, to: Location): void;
}

/** What came of offering to update links while a file is renamed or moved. */
export type LinkOffer =
  /** Nothing to update: rename or move as usual. */
  | { readonly kind: 'plain' }
  /** Handled here: the operation that renamed the note, or none when cancelled. */
  | { readonly kind: 'done'; readonly operation: Operation | undefined };

export interface NoteTools {
  openNote(location: Location): Promise<void>;
  openToday(): Promise<void>;
  /** Opens the host's capture window, or the capture dialog where there is none. */
  quickCapture(): Promise<void>;
  setCaptureText(text: string): void;
  saveCapture(): Promise<void>;
  /** Asks for a new name or folder for the note at `from`. */
  openRename(from: Location, path: string): Promise<void>;
  setRenameName(name: string): void;
  previewRename(): Promise<void>;
  /** Renames and rewrites the links shown in the preview. */
  confirmRename(): Promise<void>;
  /** Renames without touching links (offered renames only). */
  renamePlain(): void;
  cancelRename(): void;
  offerLinkUpdate(from: Location, to: Location): Promise<LinkOffer>;
}

/** @param setUp opens the notes setup when there is no notes folder yet. */
export function createNoteTools(context: NoteToolsContext, setUp: () => Promise<void>): NoteTools {
  let settleOffer: ((offer: LinkOffer) => void) | undefined;

  function set(state: NotesState): void {
    context.setState(state);
    context.redraw();
  }

  const current = () => context.state().notes;
  const client = () => context.state().client;

  function settle(offer: LinkOffer): void {
    const resolve = settleOffer;
    settleOffer = undefined;
    resolve?.(offer);
  }

  async function notesRoot(): Promise<Location | undefined> {
    const setup = await client().getNotesSetup();
    return setup.root != null && setup.rootExists ? setup.root : undefined;
  }

  const tools: NoteTools = {
    async openNote(location) {
      try {
        await context.openNote(location);
      } catch (error) {
        context.toast(errorText(error));
      }
    },

    async openToday() {
      try {
        if ((await notesRoot()) === undefined) return setUp();
        const note = await client().openDailyNote(localDate());
        await tools.openNote(note.location);
      } catch (error) {
        context.toast(errorText(error));
      }
    },

    async quickCapture() {
      try {
        if ((await notesRoot()) === undefined) return setUp();
        if (!(await client().openQuickCapture())) set({ phase: 'capture', text: '', busy: false });
      } catch (error) {
        context.toast(errorText(error));
      }
    },

    setCaptureText(text) {
      const state = current();
      if (state.phase === 'capture') set({ ...state, text, error: undefined });
    },

    async saveCapture() {
      const state = current();
      if (state.phase !== 'capture' || state.busy || state.text.trim() === '') return;
      set({ ...state, busy: true, error: undefined });
      try {
        const note = await client().captureNote(state.text, localDate());
        set({ phase: 'closed' });
        context.toast(t('notes', 'captured', { name: note.path }));
      } catch (error) {
        set({ ...state, busy: false, error: errorText(error) });
      }
    },

    async openRename(from, path) {
      try {
        const root = await notesRoot();
        if (root === undefined) return setUp();
        set({ phase: 'rename', from, root, name: path, offered: false, busy: false });
      } catch (error) {
        context.toast(errorText(error));
      }
    },

    setRenameName(name) {
      const state = current();
      if (state.phase !== 'rename' || state.busy) return;
      set({ ...state, name, preview: undefined, error: undefined });
    },

    async previewRename() {
      const state = current();
      if (state.phase !== 'rename' || state.busy || state.root === undefined) return;
      const name = state.name.trim();
      const to = noteLocation(state.root, isNoteName(name) ? name : `${name}.md`);
      set({ ...state, busy: true, error: undefined });
      try {
        const preview = await client().previewNoteRename(state.from, to);
        set({ ...state, to, preview, busy: false, error: undefined });
      } catch (error) {
        set({ ...state, busy: false, error: errorText(error) });
      }
    },

    async confirmRename() {
      const state = current();
      if (state.phase !== 'rename' || state.busy) return;
      const { from, to, preview } = state;
      if (to === undefined || preview === undefined) return;
      set({ ...state, busy: true, error: undefined });
      try {
        const operation = await client().renameNote(from, to, preview.token);
        set({ phase: 'closed' });
        settle({ kind: 'done', operation });
        context.renamed?.(from, to);
      } catch (error) {
        // The notes may have changed: show what would change now before asking again.
        let fresh = state.preview;
        try {
          fresh = await client().previewNoteRename(from, to);
        } catch {
          fresh = undefined;
        }
        set({ ...state, preview: fresh, busy: false, error: errorText(error) });
      }
    },

    renamePlain() {
      if (current().phase !== 'rename') return;
      set({ phase: 'closed' });
      settle({ kind: 'plain' });
    },

    cancelRename() {
      if (current().phase !== 'rename') return;
      set({ phase: 'closed' });
      settle({ kind: 'done', operation: undefined });
    },

    async offerLinkUpdate(from, to) {
      let preview: Awaited<ReturnType<NoteToolsClient['previewNoteRename']>>;
      try {
        // Refused for anything outside the notes folder, which is then an ordinary rename.
        preview = await client().previewNoteRename(from, to);
      } catch {
        return { kind: 'plain' };
      }
      // Another dialog is open, or nothing links here: nothing to ask.
      if (preview.changes.length === 0 || current().phase !== 'closed') return { kind: 'plain' };
      return new Promise<LinkOffer>((resolve) => {
        settleOffer = resolve;
        set({
          phase: 'rename',
          from,
          to,
          name: preview.toPath,
          preview,
          offered: true,
          busy: false,
        });
      });
    },
  };
  return tools;
}
