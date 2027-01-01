/**
 * Notes (task 0337): plain Markdown files in one folder the person chooses. Mirrors the backend's
 * `notes` transport types. New notes are written with the `createFile` operation and changes with
 * `saveEditableFile`; the daily note, quick capture, pasted images and renames with link updates
 * (task 0531) are explicit actions the backend writes itself.
 */
import type { Location } from './location';

/** Where notes live and what setup would suggest. */
export interface NotesSetup {
  /** The configured notes folder; absent until notes are set up. */
  readonly root?: Location | null;
  /** Whether the configured folder currently exists as a folder. */
  readonly rootExists: boolean;
  /** The folder setup suggests on this host; absent on a server, which guesses none. */
  readonly suggestedRoot?: Location | null;
}

/** One note in the list of the notes folder. */
export interface NoteListEntry {
  readonly location: Location;
  /** Path inside the notes folder, with `/` separators. */
  readonly path: string;
  readonly modifiedAt?: number | null;
}

/** The notes, most recently changed first. */
export interface NoteList {
  readonly notes: readonly NoteListEntry[];
  /** There are more notes than are listed. */
  readonly truncated: boolean;
}

/** Which search produced the hits. */
export type NotesSearchStrategy = 'semantic' | 'text';

export interface SearchNotesRequest {
  /** Workspace whose semantic consent applies; without one only the text search runs. */
  readonly workspaceId?: string;
  readonly query: string;
  readonly limit?: number;
}

/** One matching note. */
export interface NoteHit {
  readonly location: Location;
  /** Path inside the notes folder, with `/` separators. */
  readonly path: string;
  readonly title: string;
  readonly tags: readonly string[];
  readonly snippet: string;
  readonly score: number;
}

export interface NotesSearchResult {
  readonly strategy: NotesSearchStrategy;
  readonly hits: readonly NoteHit[];
}

/** One note's text, with the revision `saveEditableFile` expects. */
export interface Note {
  readonly location: Location;
  readonly path: string;
  readonly content: string;
  readonly revision: string;
}

/** One finished terminal command included in a draft. */
export interface NoteTerminalBlock {
  readonly command: string;
  readonly exitCode: number;
  readonly output: string;
}

/** Turns a terminal assistant session into a draft note (desktop host only). */
export interface DraftNoteRequest {
  readonly sessionId?: string;
  readonly blocks: readonly NoteTerminalBlock[];
  readonly workingDirectory: string;
  readonly shell?: string;
  readonly host?: string;
  readonly titleHint?: string;
}

/** A note proposed for review. Nothing is written until the person saves it. */
export interface NoteDraft {
  readonly title: string;
  /** Suggested file name inside the notes folder, ending in `.md`. */
  readonly fileName: string;
  readonly tags: readonly string[];
  /** The complete Markdown file, front matter included. */
  readonly content: string;
  /** Values replaced by a `[redacted…]` mark, for the person to check. */
  readonly redactions: number;
}

/** A note the terminal assistant proposes to create (`path` absent) or replace. */
export interface NoteProposal {
  readonly path?: string;
  readonly draft: NoteDraft;
}

/** Where quick capture appends. */
export type NotesCaptureTarget = 'inbox' | 'daily';

/** Daily note, quick capture and attachment settings (task 0531). */
export interface NotesPreferences {
  /** Folder of daily notes, inside the notes folder. */
  readonly dailyFolder: string;
  /** File name of a daily note: `YYYY`, `YY`, `MM`, `DD`. */
  readonly dailyFormat: string;
  /** Note new daily notes start from; empty for a plain title. */
  readonly dailyTemplate: string;
  /** Folder for pasted images, next to the note. */
  readonly attachmentsFolder: string;
  readonly captureTarget: NotesCaptureTarget;
  readonly inboxPath: string;
  /** Desktop global shortcut for quick capture; empty turns it off. */
  readonly captureShortcut: string;
}

/** One link to a note. */
export interface NoteBacklink {
  readonly location: Location;
  readonly path: string;
  readonly title: string;
  readonly snippet: string;
  /** Zero-based line number. */
  readonly line: number;
}

export interface NoteBacklinks {
  /** Absent when the file is not a note in the notes folder. */
  readonly path?: string | null;
  readonly backlinks: readonly NoteBacklink[];
  readonly truncated: boolean;
}

/** A note a rename rewrites. */
export interface NoteRewrite {
  readonly path: string;
  readonly lines: readonly {
    readonly line: number;
    readonly before: string;
    readonly after: string;
  }[];
}

export interface NoteRenamePreview {
  readonly fromPath: string;
  readonly toPath: string;
  readonly changes: readonly NoteRewrite[];
  /** Identifies exactly this preview; applying is refused when the notes changed since. */
  readonly token: string;
}

/** A note that was opened, created or added to. */
export interface NoteTarget {
  readonly location: Location;
  readonly path: string;
  readonly created: boolean;
}

/** A saved pasted image. */
export interface NoteAttachment {
  readonly location: Location;
  readonly markdown: string;
}
