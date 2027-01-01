import type {
  DraftNoteRequest,
  Location,
  Note,
  NoteAttachment,
  NoteBacklinks,
  NoteDraft,
  NoteHit,
  NoteList,
  NoteRenamePreview,
  NotesPreferences,
  NotesSearchResult,
  NotesSetup,
  NoteTarget,
  Operation,
  SearchNotesRequest,
} from '../../models';
import { desktopHostRequiredError } from '../fetch-mutator';
import type { MockContext } from './mock-context';
import { MockClientError } from './mock-shared';
import type { NotesClient } from './notes-client';

const SUGGESTED_ROOT: Location = { providerId: 'mock', uri: 'mock:///Procyon%20Notes' };

const DEFAULT_PREFERENCES: NotesPreferences = {
  dailyFolder: 'daily',
  dailyFormat: 'YYYY-MM-DD',
  dailyTemplate: '',
  attachmentsFolder: 'attachments',
  captureTarget: 'inbox',
  inboxPath: 'inbox.md',
  captureShortcut: '',
};

/** Sample notes for the mock host; only the actions of task 0531 change the copy a client holds. */
const SAMPLE_NOTES: Readonly<Record<string, string>> = {
  'ops/replace-nginx-certificate.md':
    '---\ntitle: Replace nginx TLS certificate\ntags: [nginx, tls]\n---\n' +
    '# Replace nginx TLS certificate\n\n## Steps\n1. Copy the chain:\n' +
    '```bash\nsudo cp fullchain.pem /etc/nginx/certs/\n```\n2. Check and reload:\n' +
    '```bash\nsudo nginx -t && sudo systemctl reload nginx\n```\n' +
    'See [[create-a-csr]] for the request.\n',
  'create-a-csr.md':
    '---\ntitle: Create a CSR\ntags: [openssl, tls]\n---\n# Create a CSR\n\n' +
    '```bash\nopenssl req -new -newkey rsa:2048 -nodes -keyout <domain>.key -out <domain>.csr\n```\n',
};

function frontMatterValue(text: string, key: string): string | undefined {
  const match = new RegExp(`^${key}:\\s*(.+)$`, 'm').exec(text);
  return match?.[1]?.trim();
}

/** A note's file name without its extension. */
function stem(path: string): string {
  return (path.split('/').at(-1) ?? path).replace(/\.(md|markdown|txt)$/i, '');
}

/** In-memory notes for `pnpm dev:mock`: a fixed folder, sample notes and a plain text search. */
export class MockNotesClient implements NotesClient {
  private root: Location | undefined;
  private readonly notes: Record<string, string> = { ...SAMPLE_NOTES };
  private preferences: NotesPreferences = DEFAULT_PREFERENCES;

  constructor(private readonly ctx: MockContext) {}

  private setup(): NotesSetup {
    return {
      root: this.root ?? null,
      rootExists: this.root !== undefined,
      suggestedRoot: SUGGESTED_ROOT,
    };
  }

  private noteLocation(path: string): Location {
    const base = (this.root ?? SUGGESTED_ROOT).uri.replace(/\/$/, '');
    return {
      providerId: 'mock',
      uri: `${base}/${path.split('/').map(encodeURIComponent).join('/')}`,
    };
  }

  getNotesSetup(signal?: AbortSignal): Promise<NotesSetup> {
    return this.ctx.perform('getNotesSetup', signal, () => this.setup());
  }

  listNotes(signal?: AbortSignal): Promise<NoteList> {
    return this.ctx.perform('listNotes', signal, () => {
      if (this.root === undefined) {
        throw new MockClientError('invalidRequest', 'Notes are not set up yet.');
      }
      return {
        notes: Object.keys(this.notes).map((path) => ({
          location: this.noteLocation(path),
          path,
        })),
        truncated: false,
      };
    });
  }

  setNotesRoot(location: Location, signal?: AbortSignal): Promise<NotesSetup> {
    return this.ctx.perform('setNotesRoot', signal, () => {
      this.root = location;
      return this.setup();
    });
  }

  searchNotes(request: SearchNotesRequest, signal?: AbortSignal): Promise<NotesSearchResult> {
    return this.ctx.perform('searchNotes', signal, () => {
      if (this.root === undefined) {
        throw new MockClientError('invalidRequest', 'Notes are not set up yet.');
      }
      const terms = request.query
        .toLowerCase()
        .split(/[^\p{L}\p{N}]+/u)
        .filter((term) => term.length >= 2);
      const hits: NoteHit[] = [];
      for (const [path, text] of Object.entries(this.notes)) {
        const lower = text.toLowerCase();
        const score = terms.filter((term) => lower.includes(term)).length;
        if (score === 0) continue;
        const tags =
          frontMatterValue(text, 'tags')
            ?.replace(/^\[|\]$/g, '')
            .split(/,\s*/) ?? [];
        hits.push({
          location: this.noteLocation(path),
          path,
          title: frontMatterValue(text, 'title') ?? path,
          tags,
          snippet:
            text.split('\n').find((line) => terms.some((t) => line.toLowerCase().includes(t))) ??
            '',
          score,
        });
      }
      hits.sort((a, b) => b.score - a.score || a.path.localeCompare(b.path));
      return { strategy: 'text', hits: hits.slice(0, request.limit ?? 8) };
    });
  }

  readNote(path: string, signal?: AbortSignal): Promise<Note> {
    return this.ctx.perform('readNote', signal, () => {
      const content = this.notes[path];
      if (content === undefined) {
        throw new MockClientError(
          'invalidRequest',
          `${path} is not available in the notes folder.`,
        );
      }
      return {
        location: this.noteLocation(path),
        path,
        content,
        revision: String(content.length),
      };
    });
  }

  /** Drafting follows the terminal, which the mock host does not have. */
  draftNote(_request: DraftNoteRequest, _signal?: AbortSignal): Promise<NoteDraft> {
    return Promise.reject(desktopHostRequiredError());
  }

  getNotesPreferences(signal?: AbortSignal): Promise<NotesPreferences> {
    return this.ctx.perform('getNotesPreferences', signal, () => this.preferences);
  }

  setNotesPreferences(
    preferences: NotesPreferences,
    signal?: AbortSignal,
  ): Promise<NotesPreferences> {
    return this.ctx.perform('setNotesPreferences', signal, () => {
      this.preferences = preferences;
      return preferences;
    });
  }

  /** The path of a note below the configured folder. */
  private pathOf(location: Location): string | undefined {
    const base = `${(this.root ?? SUGGESTED_ROOT).uri.replace(/\/$/, '')}/`;
    if (!location.uri.startsWith(base)) return undefined;
    return location.uri.slice(base.length).split('/').map(decodeURIComponent).join('/');
  }

  getNoteBacklinks(location: Location, signal?: AbortSignal): Promise<NoteBacklinks> {
    return this.ctx.perform('getNoteBacklinks', signal, () => {
      const path = this.root === undefined ? undefined : this.pathOf(location);
      if (path === undefined || this.notes[path] === undefined) {
        return { backlinks: [], truncated: false };
      }
      const name = stem(path);
      const backlinks = Object.entries(this.notes).flatMap(([source, text]) => {
        const line = text.split('\n').findIndex((value) => value.includes(`[[${name}`));
        return source === path || line < 0
          ? []
          : [
              {
                location: this.noteLocation(source),
                path: source,
                title: frontMatterValue(text, 'title') ?? stem(source),
                snippet: text.split('\n')[line] ?? '',
                line,
              },
            ];
      });
      return { path, backlinks, truncated: false };
    });
  }

  private renamePreview(from: Location, to: Location): NoteRenamePreview {
    const fromPath = this.pathOf(from);
    const toPath = this.pathOf(to);
    if (fromPath === undefined || toPath === undefined || this.notes[fromPath] === undefined) {
      throw new MockClientError('invalidRequest', 'The note is not in the notes folder.');
    }
    if (this.notes[toPath] !== undefined) {
      throw new MockClientError('invalidRequest', `${toPath} already exists.`);
    }
    const before = `[[${stem(fromPath)}`;
    const after = `[[${stem(toPath)}`;
    const changes = Object.entries(this.notes).flatMap(([path, text]) => {
      const lines = text
        .split('\n')
        .flatMap((value, line) =>
          value.includes(before)
            ? [{ line, before: value, after: value.replaceAll(before, after) }]
            : [],
        );
      return lines.length === 0 ? [] : [{ path, lines }];
    });
    return { fromPath, toPath, changes, token: JSON.stringify(changes) };
  }

  previewNoteRename(
    from: Location,
    to: Location,
    signal?: AbortSignal,
  ): Promise<NoteRenamePreview> {
    return this.ctx.perform('previewNoteRename', signal, () => this.renamePreview(from, to));
  }

  renameNote(
    from: Location,
    to: Location,
    token: string,
    signal?: AbortSignal,
  ): Promise<Operation> {
    return this.ctx.perform('renameNote', signal, () => {
      const preview = this.renamePreview(from, to);
      if (preview.token !== token) {
        throw new MockClientError('invalidRequest', 'The notes changed.');
      }
      for (const change of preview.changes) {
        let text = this.notes[change.path] ?? '';
        for (const line of change.lines) text = text.replace(line.before, line.after);
        this.notes[change.path] = text;
      }
      this.notes[preview.toPath] = this.notes[preview.fromPath] ?? '';
      delete this.notes[preview.fromPath];
      this.ctx.operationSequence += 1;
      const operation: Operation = {
        id: `mock-operation-${this.ctx.seed}-${this.ctx.operationSequence}`,
        kind: 'rename',
        state: 'completed',
        sources: [{ id: from.uri, location: from }],
        progress: { completedItems: 1, completedBytes: 0 },
        conflictPolicy: 'ask',
        createdAt: '2026-01-01T00:00:00.000Z',
        startedAt: '2026-01-01T00:00:00.000Z',
      };
      this.ctx.operations.set(operation.id, operation);
      return operation;
    });
  }

  private target(path: string, initial: string): NoteTarget {
    if (this.root === undefined) {
      throw new MockClientError('invalidRequest', 'Notes are not set up yet.');
    }
    const created = this.notes[path] === undefined;
    if (created) this.notes[path] = initial;
    return { location: this.noteLocation(path), path, created };
  }

  private dailyPath(date: string): string {
    const [year = '', month = '', day = ''] = date.split('-');
    const name = this.preferences.dailyFormat
      .replace('YYYY', year)
      .replace('YY', year.slice(2))
      .replace('MM', month)
      .replace('DD', day);
    return [this.preferences.dailyFolder, `${name}.md`].filter(Boolean).join('/');
  }

  openDailyNote(date: string, signal?: AbortSignal): Promise<NoteTarget> {
    return this.ctx.perform('openDailyNote', signal, () =>
      this.target(this.dailyPath(date), `# ${date}\n\n`),
    );
  }

  captureNote(text: string, date: string, signal?: AbortSignal): Promise<NoteTarget> {
    return this.ctx.perform('captureNote', signal, () => {
      const path =
        this.preferences.captureTarget === 'daily'
          ? this.dailyPath(date)
          : this.preferences.inboxPath;
      const target = this.target(path, '# Inbox\n\n');
      this.notes[path] += `- ${text.trim()}\n`;
      return target;
    });
  }

  saveNoteAttachment(
    note: Location,
    _dataBase64: string,
    signal?: AbortSignal,
  ): Promise<NoteAttachment> {
    return this.ctx.perform('saveNoteAttachment', signal, () => {
      const path = this.pathOf(note) ?? 'note.md';
      const file = `${this.preferences.attachmentsFolder}/${stem(path)}-20260101-000000.png`;
      return { location: this.noteLocation(file), markdown: `![](${file})` };
    });
  }

  openQuickCapture(): Promise<boolean> {
    return Promise.resolve(false);
  }

  closeQuickCapture(): Promise<void> {
    return Promise.resolve();
  }
}
