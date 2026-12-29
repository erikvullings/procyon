import { describe, expect, it, vi } from 'vitest';
import type { EntrySummary } from '../../models';
import {
  createFileViewerController,
  type FileViewerClient,
  type FileViewerState,
} from './file-viewer-controller';
import { loadPdfDocument } from './pdf-preview';

vi.mock('./pdf-preview', () => ({ loadPdfDocument: vi.fn() }));

const entry: EntrySummary = {
  id: 'scan',
  location: { providerId: 'local', uri: 'file:///tmp/scan.pdf' },
  name: 'scan.pdf',
  extension: 'pdf',
  kind: 'file',
  hidden: false,
  readOnly: false,
  metadataRevision: 1,
};

const locked = Object.assign(new Error('password'), { name: 'PasswordException' });
const opened = { numPages: 2, cleanup: vi.fn(), getOutline: () => Promise.resolve(null) };

function open() {
  const startOperation = vi.fn().mockResolvedValue({});
  const client = {
    readFileRange: vi.fn().mockResolvedValue({ data: [1], offset: 0, length: 1, eof: true }),
    readGeoFile: vi.fn().mockRejectedValue(new Error('not geographic')),
    startOperation,
  } as unknown as FileViewerClient;
  let state: FileViewerState | undefined;
  const controller = createFileViewerController({
    client,
    entry,
    update: (next) => {
      state = next;
    },
  });
  const content = () => (state?.status === 'ready' ? state.content : undefined);
  return { controller, content, startOperation };
}

describe('PDF viewer', () => {
  it('asks for the password of a protected file and says when it is wrong', async () => {
    vi.mocked(loadPdfDocument).mockRejectedValue(locked);
    const { controller, content } = open();

    await vi.waitFor(() => expect(content()).toEqual({ kind: 'pdfLocked', wrongPassword: false }));
    controller.unlockDocument('nope');
    await vi.waitFor(() => expect(content()).toEqual({ kind: 'pdfLocked', wrongPassword: true }));
  });

  it('opens with the password and remembers it for saving', async () => {
    vi.mocked(loadPdfDocument)
      .mockRejectedValueOnce(locked)
      .mockResolvedValue(opened as never);
    const { controller, content } = open();
    await vi.waitFor(() => expect(content()?.kind).toBe('pdfLocked'));

    controller.unlockDocument('secret');

    await vi.waitFor(() =>
      expect(content()).toMatchObject({ kind: 'pdf', editable: true, password: 'secret' }),
    );
    expect(loadPdfDocument).toHaveBeenLastCalledWith(expect.anything(), 'secret');
  });

  it('saves edited pages as a new file that never replaces anything unasked', async () => {
    vi.mocked(loadPdfDocument).mockResolvedValue(opened as never);
    const { controller, content, startOperation } = open();
    await vi.waitFor(() => expect(content()?.kind).toBe('pdf'));
    const edit = { action: 'arrange' as const, arrangement: [{ page: 2, rotate: 0 }] };

    await controller.savePdfPages(edit);

    expect(startOperation).toHaveBeenCalledWith({
      type: 'editPdf',
      sources: [entry.location],
      conflictPolicy: 'ask',
      pdfEdit: edit,
    });
  });
});
