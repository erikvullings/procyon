/**
 * The state of one Notes tab (task 0571): the list, the search and the note being edited. Every
 * write goes through the editor save or a create that never replaces, so nothing is overwritten
 * silently; an edit is saved before another note takes its place.
 */
import type { NotesClient } from '../../api/client/notes-client';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { errorText, t } from '../../i18n';
import type { EditableFile, Location, NoteHit, NoteListEntry } from '../../models';
import { base64Encode } from '../tools/transforms';
import { fileNameFor, localDate, noteLocation, slugify } from './notes-state';

export type NotesViewClient = Pick<
  NotesClient,
  'getNotesSetup' | 'listNotes' | 'searchNotes' | 'openDailyNote'
> &
  Pick<WorkspaceClient, 'createFileWithContent' | 'loadEditableFile' | 'saveEditableFile'>;

export interface OpenNote {
  readonly location: Location;
  /** Inside the notes folder, with `/` separators. */
  readonly path: string;
  readonly content: string;
  /** What is on disk, as last read or written here. */
  readonly saved: string;
  readonly file: EditableFile;
}

export interface NotesViewState {
  phase: 'loading' | 'setup' | 'ready';
  root: Location | undefined;
  notes: readonly NoteListEntry[];
  truncated: boolean;
  query: string;
  /** Search results; undefined while the whole list is shown. */
  hits: readonly NoteHit[] | undefined;
  selected: OpenNote | undefined;
  /** Another note is taking this one's place; typing now would be lost. */
  busy: boolean;
  error: string | undefined;
}

export interface NotesViewOptions {
  readonly client: NotesViewClient;
  readonly redraw: () => void;
  readonly today?: () => string;
  /** How long to wait between looks for a renamed note. */
  readonly pause?: () => Promise<void>;
}

const SEARCH_LIMIT = 20;
const RENAME_LOOKS = 20;

const utf8 = new TextEncoder();

export const isDirty = (note: OpenNote | undefined): boolean =>
  note !== undefined && note.content !== note.saved;

const same = (left: Location, right: Location): boolean =>
  left.providerId === right.providerId && left.uri === right.uri;

/** `a/./b/../c` as `a/c`. */
function collapse(path: string): string {
  const parts: string[] = [];
  for (const part of path.split('/')) {
    if (part === '..') parts.pop();
    else if (part !== '' && part !== '.') parts.push(part);
  }
  return parts.join('/');
}

export function createNotesViewController(options: NotesViewOptions) {
  const { client, redraw } = options;
  const state: NotesViewState = {
    phase: 'loading',
    root: undefined,
    notes: [],
    truncated: false,
    query: '',
    hits: undefined,
    selected: undefined,
    busy: false,
    error: undefined,
  };
  let searchRequest = 0;
  let openRequest = 0;
  let saving: Promise<boolean> | undefined;

  const fail = (error: unknown): void => {
    state.error = errorText(error);
    redraw();
  };

  async function refresh(): Promise<void> {
    try {
      const { root, rootExists } = await client.getNotesSetup();
      if (root === undefined || root === null || !rootExists) {
        state.phase = 'setup';
      } else {
        const listed = await client.listNotes();
        state.root = root;
        state.notes = listed.notes;
        state.truncated = listed.truncated;
        state.phase = 'ready';
      }
      redraw();
    } catch (error) {
      state.phase = 'ready';
      fail(error);
    }
  }

  async function write(): Promise<boolean> {
    const note = state.selected;
    if (note === undefined || !isDirty(note)) return true;
    const { content } = note;
    try {
      const saved = await client.saveEditableFile({
        location: note.location,
        content,
        encoding: note.file.encoding,
        lineEnding: note.file.lineEnding,
        byteOrderMark: note.file.byteOrderMark,
        expectedRevision: note.file.revision,
        overwriteConflict: false,
      });
      // The person keeps typing while a save is under way.
      const now = state.selected;
      if (now !== undefined && same(now.location, note.location)) {
        state.selected = {
          ...now,
          saved: content,
          file: { ...now.file, revision: saved.revision },
        };
      }
      state.error = undefined;
      redraw();
      return true;
    } catch (error) {
      fail(error);
      return false;
    }
  }

  /** False when there is an edit that could not be saved. */
  async function save(): Promise<boolean> {
    while (saving !== undefined) await saving;
    saving = write();
    try {
      return await saving;
    } finally {
      saving = undefined;
    }
  }

  async function load(location: Location, path: string): Promise<void> {
    const request = ++openRequest;
    try {
      const file = await client.loadEditableFile({ location });
      if (request !== openRequest) return;
      state.selected = { location, path, content: file.content, saved: file.content, file };
      state.error = undefined;
      redraw();
    } catch (error) {
      if (request === openRequest) fail(error);
    }
  }

  /** Runs what replaces the note on screen, with the editor closed to typing. */
  async function switching(work: () => Promise<void>): Promise<void> {
    state.busy = true;
    redraw();
    try {
      await work();
    } finally {
      state.busy = false;
      redraw();
    }
  }

  function pathOf(location: Location): string {
    const listed = state.notes.find((note) => same(note.location, location));
    const hit = state.hits?.find((note) => same(note.location, location));
    return listed?.path ?? hit?.path ?? decodeURIComponent(location.uri.split('/').at(-1) ?? '');
  }

  async function open(location: Location): Promise<void> {
    if (state.selected !== undefined && same(state.selected.location, location)) return;
    await switching(async () => {
      if (await save()) await load(location, pathOf(location));
    });
  }

  return {
    state,
    refresh,
    save,
    open,
    edit(content: string): void {
      if (state.selected !== undefined) state.selected = { ...state.selected, content };
    },
    /** Drops the edit and shows what is on disk. */
    async reload(): Promise<void> {
      const note = state.selected;
      if (note !== undefined) await load(note.location, note.path);
    },
    async search(query: string): Promise<void> {
      state.query = query;
      const request = ++searchRequest;
      if (query.trim() === '') {
        state.hits = undefined;
        redraw();
        return;
      }
      try {
        const result = await client.searchNotes({ query, limit: SEARCH_LIMIT });
        if (request !== searchRequest) return;
        state.hits = result.hits;
        redraw();
      } catch (error) {
        if (request === searchRequest) fail(error);
      }
    },
    openToday: (): Promise<void> =>
      switching(async () => {
        if (!(await save())) return;
        try {
          const note = await client.openDailyNote((options.today ?? localDate)());
          await refresh();
          await load(note.location, note.path);
        } catch (error) {
          fail(error);
        }
      }),
    /** A new note named after `title`; an existing one of that name is opened instead. */
    async create(title: string): Promise<void> {
      const name = title.trim();
      const { root } = state;
      if (root === undefined || slugify(name) === '') return;
      await switching(async () => {
        if (!(await save())) return;
        const path = fileNameFor(name);
        const location = noteLocation(root, path);
        try {
          await client.createFileWithContent(location, base64Encode(utf8.encode(`# ${name}\n`)));
        } catch (error) {
          if ((error as { code?: unknown }).code !== 'destinationAlreadyExists') return fail(error);
        }
        await refresh();
        await load(location, path);
      });
    },
    /**
     * For a tab that closes: saves, and when that is refused keeps the text as a copy beside the
     * note. Returns the copy's path.
     */
    async dispose(): Promise<string | undefined> {
      if (await save()) return undefined;
      const note = state.selected;
      if (note === undefined || state.root === undefined) return undefined;
      const day = (options.today ?? localDate)();
      const path = note.path.replace(/(\.[^./]+)?$/u, ` (unsaved ${day})$1`);
      await client.createFileWithContent(
        noteLocation(state.root, path),
        base64Encode(utf8.encode(note.content)),
      );
      return path;
    },
    /**
     * Follows a rename that was started elsewhere: once the note has left `from`, shows what is
     * there now. Gives up quietly when it stays, as after Cancel.
     */
    async followRename(from: Location, to: Location): Promise<void> {
      const pause =
        options.pause ?? (() => new Promise<void>((resolve) => setTimeout(resolve, 250)));
      const shown = (): boolean =>
        state.selected !== undefined && same(state.selected.location, from);
      const follow = async (): Promise<void> => {
        for (let look = 0; look < RENAME_LOOKS; look += 1) {
          await pause();
          await refresh();
          if (state.notes.some((note) => same(note.location, to))) break;
        }
        if (!shown()) return;
        if (state.notes.some((note) => same(note.location, to))) await load(to, pathOf(to));
        else state.error = t('notes', 'viewMoved');
      };
      await (shown() ? switching(follow) : follow());
    },
    /** The note a link in the preview names, by path or by file name. */
    resolve(target: string): Location | undefined {
      const wanted = target.toLowerCase();
      const withExtension = /\.(md|markdown|txt)$/u.test(wanted) ? wanted : `${wanted}.md`;
      const folder = state.selected?.path.split('/').slice(0, -1).join('/').toLowerCase() ?? '';
      const paths = [collapse(`${folder}/${withExtension}`), collapse(withExtension)];
      const byPath = paths
        .map((path) => state.notes.find((note) => note.path.toLowerCase() === path))
        .find((note) => note !== undefined);
      return (
        byPath ??
        state.notes.find((note) => note.path.toLowerCase().endsWith(`/${collapse(withExtension)}`))
      )?.location;
    },
  };
}

export type NotesViewController = ReturnType<typeof createNotesViewController>;
