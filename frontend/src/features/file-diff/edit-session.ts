/** Files being edited inside the compare dialog, and the guard against losing those edits. */
import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import type { EntrySummary, Location } from '../../models';
import {
  createFileEditorController,
  type FileEditorController,
  type FileEditorState,
} from '../editor/file-editor-controller';

export type EditableFileClient = Pick<WorkspaceClient, 'loadEditableFile' | 'saveEditableFile'>;

export interface NamedLocation {
  readonly location: Location;
  readonly name: string;
  /** A copy of a committed version: saving into it would save nowhere. */
  readonly readOnly?: boolean;
}

export interface EditSession {
  /** Whether closing now would lose edits. */
  readonly dirty: boolean;
  /** Saves every edited file; false if one could not be written. */
  saveAll(): Promise<boolean>;
  dispose(): void;
}

export interface EditedFile {
  readonly controller: FileEditorController;
  state(): FileEditorState;
}

function entryFor({ location, name }: NamedLocation): EntrySummary {
  const dot = name.lastIndexOf('.');
  return {
    id: location.uri,
    location,
    name,
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 0,
    ...(dot > 0 ? { extension: name.slice(dot + 1) } : {}),
  };
}

/** One file, loaded and saved exactly as the editor does it (encoding, line ends, conflicts). */
export function openEditedFile(
  client: EditableFileClient,
  file: NamedLocation,
  redraw: () => void,
): EditedFile {
  let state: FileEditorState = { status: 'loading', entry: entryFor(file) };
  const controller = createFileEditorController({
    client,
    entry: state.entry,
    update: (next) => {
      state = next;
      redraw();
    },
  });
  return { controller, state: () => state };
}

export function isDirty(file: EditedFile): boolean {
  const state = file.state();
  return state.status === 'ready' && state.dirty;
}

export async function saveIfDirty(file: EditedFile): Promise<boolean> {
  return isDirty(file) ? file.controller.save() : true;
}
