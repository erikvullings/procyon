import type { OperationClient, WorkspaceClient } from '../../api/client/file-manager-client';
import type { EntrySummary, PdfEdit } from '../../models';
import { readEntireFileBytes } from './content-preview';
import { loadPdfDocument, type PDFDocumentProxy } from './pdf-preview';

/** A PDF that opens only with a password; none is kept while it is locked. */
export interface FileViewerPdfLockedContent {
  readonly kind: 'pdfLocked';
  readonly wrongPassword: boolean;
}

/** The parsed document, or why it stays closed. */
export async function openPdf(
  client: Pick<WorkspaceClient, 'readFileRange'>,
  entry: EntrySummary,
  signal: AbortSignal,
  password: string | undefined,
): Promise<PDFDocumentProxy | FileViewerPdfLockedContent> {
  const bytes = await readEntireFileBytes(client, entry, signal);
  try {
    return await loadPdfDocument(bytes, password);
  } catch (error: unknown) {
    if (!(error instanceof Error) || error.name !== 'PasswordException') throw error;
    return { kind: 'pdfLocked', wrongPassword: password !== undefined };
  }
}

/** Writes the edited pages to a new file through the operation engine, which asks before it
 * replaces anything (task 0537). */
export async function savePdfPages(
  client: Pick<OperationClient, 'startOperation'>,
  entry: EntrySummary,
  edit: PdfEdit,
): Promise<void> {
  await client.startOperation({
    type: 'editPdf',
    sources: [entry.location],
    conflictPolicy: 'ask',
    pdfEdit: edit,
  });
}
