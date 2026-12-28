/** What the editor and the viewer add for a note (task 0531): backlinks and pasted images. */
import m from 'mithril';
import { toast } from 'mithril-materialized';
import type { NotesClient } from '../../api/client/notes-client';
import type { EntrySummary } from '../../models';
import { BacklinksPanel } from './backlinks-panel';
import { noteImageSaver } from './note-images';
import type { NotesController } from './notes-controller';
import { isNoteName } from './notes-state';

export interface NoteViewExtras {
  readonly footer?: m.Children;
  readonly onImage?: (file: File) => Promise<string | undefined>;
}

/** Nothing for a file that cannot be a note; the host decides whether it is in the notes folder. */
export function noteViewExtras(
  client: Pick<NotesClient, 'getNoteBacklinks' | 'saveNoteAttachment'>,
  controller: NotesController | undefined,
  entry: EntrySummary,
  version: string,
): NoteViewExtras {
  if (controller === undefined || !isNoteName(entry.name)) return {};
  return {
    footer: m(BacklinksPanel, {
      client,
      location: entry.location,
      version,
      onOpen: (location) => void controller.openNote(location),
      onRename: (location, path) => void controller.openRename(location, path),
    }),
    onImage: noteImageSaver(client, entry.location, (message) => toast({ html: message })),
  };
}
