import type { DocumentPreviewClient } from '../../../api/client/document-preview-client';
import type { WorkspaceClient } from '../../../api/client/workspace-client';
import { t } from '../../../i18n';
import type { EntrySummary, FontInfo } from '../../../models';
import { readEntireFileBytes } from '../content-preview';
import type { DocumentKind } from './document-kind';

/** Largest font handed to the web view; the backend refuses the same size. */
export const MAX_FONT_BYTES = 32 * 1024 * 1024;

export type FileViewerDocument = {
  readonly type: 'font';
  readonly info: FontInfo;
  readonly bytes: Uint8Array;
};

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
): Promise<FileViewerDocument> {
  switch (kind) {
    case 'font': {
      const info = await client.readFontInfo(entry.location, signal);
      const bytes = await readBounded(client, entry, signal, MAX_FONT_BYTES);
      return { type: 'font', info, bytes };
    }
  }
}
