/** What the editor and the viewer add for a note (task 0531): backlinks and pasted images. */
import m from 'mithril';
import type { NotesClient } from '../../api/client/notes-client';
import type { EntrySummary } from '../../models';
import { toast } from '../../utilities/toast';
import { BacklinksPanel } from './backlinks-panel';
import { noteImageSaver } from './note-images';
import type { NotesController } from './notes-controller';
import { isNoteName } from './notes-state';

export interface NoteViewExtras {
  readonly footer?: m.Children;
  readonly onImage?: (file: File) => Promise<string | undefined>;
}

/** The notes the host placed in the notes folder, per client, as each backlinks list arrived. */
const inNotesFolder = new WeakMap<object, Set<string>>();

/** Nothing for a file that cannot be a note; the host decides whether it is in the notes folder. */
export function noteViewExtras(
  client: Pick<NotesClient, 'getNoteBacklinks' | 'saveNoteAttachment'>,
  controller: NotesController | undefined,
  entry: EntrySummary,
  version: string,
): NoteViewExtras {
  if (controller === undefined || !isNoteName(entry.name)) return {};
  const members = inNotesFolder.get(client) ?? new Set<string>();
  inNotesFolder.set(client, members);
  const { uri } = entry.location;
  return {
    footer: m(BacklinksPanel, {
      client,
      location: entry.location,
      version,
      onMembership: (member) => {
        if (member) members.add(uri);
        else members.delete(uri);
      },
      onOpen: (location) => void controller.openNote(location),
      onRename: (location, path) => void controller.openRename(location, path),
    }),
    // Elsewhere a pasted image keeps the editor's own behaviour.
    ...(members.has(uri)
      ? { onImage: noteImageSaver(client, entry.location, (text) => toast({ text })) }
      : {}),
  };
}
