/** Saving an image pasted or dropped into a note (task 0531). */
import type { NotesClient } from '../../api/client/notes-client';
import { errorText } from '../../i18n';
import type { Location } from '../../models';

/** Largest image sent; the host refuses larger ones too. */
const MAX_IMAGE_BYTES = 10 * 1024 * 1024;

function base64Of(bytes: Uint8Array): string {
  let binary = '';
  // In pieces: spreading megabytes into one call overflows the stack.
  for (let index = 0; index < bytes.length; index += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(index, index + 0x8000));
  }
  return btoa(binary);
}

/** The Markdown to insert for `file`, once saved beside `note`; `undefined` after a failure. */
export function noteImageSaver(
  client: Pick<NotesClient, 'saveNoteAttachment'>,
  note: Location,
  report: (message: string) => void,
): (file: File) => Promise<string | undefined> {
  return async (file) => {
    try {
      // An oversized file is not read; the host answers with the reason.
      const bytes =
        file.size > MAX_IMAGE_BYTES ? new Uint8Array() : new Uint8Array(await file.arrayBuffer());
      return (await client.saveNoteAttachment(note, base64Of(bytes))).markdown;
    } catch (error) {
      report(errorText(error));
      return undefined;
    }
  };
}
