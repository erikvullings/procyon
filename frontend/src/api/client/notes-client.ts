import type {
  DraftNoteRequest,
  Location,
  Note,
  NoteAttachment,
  NoteBacklinks,
  NoteDraft,
  NoteList,
  NoteRenamePreview,
  NotesPreferences,
  NotesSearchResult,
  NotesSetup,
  NoteTarget,
  Operation,
  SearchNotesRequest,
} from '../../models';

/**
 * Notes (task 0337). Setup, search and reading work in every host; drafting from a terminal
 * session follows the terminal and only exists in the desktop host.
 */
export interface NotesClient {
  /** Where notes live, whether that folder exists, and what setup suggests. */
  getNotesSetup(signal?: AbortSignal): Promise<NotesSetup>;
  /** Stores an existing folder as the notes folder; create it first with an operation. */
  setNotesRoot(location: Location, signal?: AbortSignal): Promise<NotesSetup>;
  /** Searches notes: semantically when the folder is indexed, by text otherwise. */
  searchNotes(request: SearchNotesRequest, signal?: AbortSignal): Promise<NotesSearchResult>;
  /** Every note in the notes folder (task 0571). */
  listNotes(signal?: AbortSignal): Promise<NoteList>;
  /** Reads one note inside the notes folder. */
  readNote(path: string, signal?: AbortSignal): Promise<Note>;
  /** Drafts a note from a terminal assistant session. Desktop only; nothing is written. */
  draftNote(request: DraftNoteRequest, signal?: AbortSignal): Promise<NoteDraft>;
  getNotesPreferences(signal?: AbortSignal): Promise<NotesPreferences>;
  setNotesPreferences(
    preferences: NotesPreferences,
    signal?: AbortSignal,
  ): Promise<NotesPreferences>;
  /** The notes linking to the note at `location` (task 0531). */
  getNoteBacklinks(location: Location, signal?: AbortSignal): Promise<NoteBacklinks>;
  /** What renaming or moving a note would change; nothing is written. */
  previewNoteRename(from: Location, to: Location, signal?: AbortSignal): Promise<NoteRenamePreview>;
  /** Renames a note and its links as one undoable operation; refused when notes changed. */
  renameNote(from: Location, to: Location, token: string, signal?: AbortSignal): Promise<Operation>;
  /** Opens today's note (`date` is the person's `YYYY-MM-DD`), creating it when missing. */
  openDailyNote(date: string, signal?: AbortSignal): Promise<NoteTarget>;
  /** Appends a line to the inbox or today's note. */
  captureNote(text: string, date: string, signal?: AbortSignal): Promise<NoteTarget>;
  /** Saves a pasted or dropped image beside `note` and returns the Markdown showing it. */
  saveNoteAttachment(
    note: Location,
    dataBase64: string,
    signal?: AbortSignal,
  ): Promise<NoteAttachment>;
  /** Opens the host's own capture window; `false` when it has none and the app shows a dialog. */
  openQuickCapture(): Promise<boolean>;
  /** Closes the host's capture window. */
  closeQuickCapture(): Promise<void>;
}
