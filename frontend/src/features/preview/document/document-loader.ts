import type { DocumentPreviewClient } from '../../../api/client/document-preview-client';
import type { WorkspaceClient } from '../../../api/client/workspace-client';
import { t } from '../../../i18n';
import type {
  CertificateFile,
  EntrySummary,
  ExecutableInfo,
  FontInfo,
  Location,
  MailPreview,
} from '../../../models';
import { mailAttachmentsRoot } from '../../navigation/archive-location';
import { previewExtension, readEntireFileBytes } from '../content-preview';
import { type CalendarDocumentData, parseCalendarText } from './calendar-parser';
import type { DocumentKind } from './document-kind';
import type { ModelFormat } from './model-guard';
import { type NotebookData, parseNotebook } from './notebook-parser';

/** Largest font handed to the web view; the backend refuses the same size. */
export const MAX_FONT_BYTES = 32 * 1024 * 1024;

/** Largest calendar or address book parsed. */
export const MAX_CALENDAR_BYTES = 4 * 1024 * 1024;
/** Largest notebook parsed; stored plots make them big. */
export const MAX_NOTEBOOK_BYTES = 32 * 1024 * 1024;

/** Largest 3D file drawn. */
export const MAX_MODEL_BYTES = 50 * 1024 * 1024;

export type FileViewerDocument =
  | { readonly type: 'font'; readonly info: FontInfo; readonly bytes: Uint8Array }
  | { readonly type: 'certificate'; readonly file: CertificateFile }
  /** `attachmentsRoot` is the folder view of the attachments, where the file allows one. */
  | {
      readonly type: 'mail';
      readonly mail: MailPreview;
      readonly attachmentsRoot: Location | undefined;
    }
  | { readonly type: 'executable'; readonly info: ExecutableInfo; readonly folder: boolean }
  | { readonly type: 'model'; readonly format: ModelFormat; readonly bytes: Uint8Array }
  | { readonly type: 'calendar'; readonly data: CalendarDocumentData }
  /** `data` is absent when the file is not an nbformat 4 notebook. */
  | { readonly type: 'notebook'; readonly data: NotebookData | undefined };

/** What the document views ask of their host. */
export interface DocumentActions {
  /** Reads a password-protected file again with `password`. */
  readonly onUnlock: (password: string) => void;
  /** Shows the file as plain text instead. */
  readonly onShowSource: () => void;
  /** Lists a message's attachments as a folder; absent where there is no pane to list them in. */
  readonly onBrowseAttachments?: (root: Location) => void;
}

/** A parsed document, rendered by `DocumentView`. */
export interface FileViewerDocumentContent {
  readonly kind: 'document';
  readonly document: FileViewerDocument;
}

export type DocumentClient = DocumentPreviewClient & Pick<WorkspaceClient, 'readFileRange'>;

async function readBounded(
  client: DocumentClient,
  entry: EntrySummary,
  signal: AbortSignal,
  maximum: number,
): Promise<Uint8Array> {
  const bytes = await readEntireFileBytes(client, entry, signal, maximum);
  if (bytes === undefined) throw new Error(t('documentPreview', 'tooLarge'));
  return bytes;
}

export async function loadDocument(
  client: DocumentClient,
  entry: EntrySummary,
  kind: DocumentKind,
  signal: AbortSignal,
  password?: string,
): Promise<FileViewerDocument> {
  switch (kind) {
    case 'font': {
      const info = await client.readFontInfo(entry.location, signal);
      const bytes = await readBounded(client, entry, signal, MAX_FONT_BYTES);
      return { type: 'font', info, bytes };
    }
    case 'certificate':
      return {
        type: 'certificate',
        file: await client.readCertificates(entry.location, password, signal),
      };
    case 'mail':
      return {
        type: 'mail',
        mail: await client.readMail(entry.location, signal),
        attachmentsRoot: mailAttachmentsRoot(entry),
      };
    case 'executable':
      return {
        type: 'executable',
        info: await client.readExecutable(entry.location, signal),
        folder: entry.kind === 'directory',
      };
    case 'model':
      return {
        type: 'model',
        format: previewExtension(entry) as ModelFormat,
        bytes: await readBounded(client, entry, signal, MAX_MODEL_BYTES),
      };
    case 'calendar': {
      const bytes = await readBounded(client, entry, signal, MAX_CALENDAR_BYTES);
      return { type: 'calendar', data: parseCalendarText(new TextDecoder().decode(bytes)) };
    }
    case 'notebook': {
      const bytes = await readBounded(client, entry, signal, MAX_NOTEBOOK_BYTES);
      return { type: 'notebook', data: parseNotebook(new TextDecoder().decode(bytes)) };
    }
  }
}
