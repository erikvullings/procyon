import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary, PaneId } from '../../models';
import {
  createFileViewerController,
  type FileViewerClient,
  type FileViewerState,
  TEXT_WINDOW_BYTES,
} from './file-viewer-controller';
import { loadPdfDocument } from './pdf-preview';

vi.mock('./pdf-preview', () => ({
  loadPdfDocument: vi.fn().mockResolvedValue({ numPages: 3, cleanup: vi.fn() }),
}));

/** Builds a fake pdf.js document whose pages' text content is `pageText[pageNumber - 1]`. */
function fakePdfDocument(pageText: readonly string[]): {
  readonly numPages: number;
  readonly getPage: (pageNumber: number) => Promise<{
    streamTextContent: () => {
      getReader: () => {
        read: () => Promise<
          { done: false; value: { items: { str: string }[] } } | { done: true; value: undefined }
        >;
        releaseLock: () => void;
      };
    };
  }>;
} {
  return {
    numPages: pageText.length,
    getPage: (pageNumber: number) => {
      let read = false;
      return Promise.resolve({
        streamTextContent: () => ({
          getReader: () => ({
            read: () => {
              if (read) return Promise.resolve({ done: true as const, value: undefined });
              read = true;
              return Promise.resolve({
                done: false as const,
                value: { items: [{ str: pageText[pageNumber - 1] ?? '' }] },
              });
            },
            releaseLock: () => undefined,
          }),
        }),
      });
    },
  };
}

function entry(overrides: Partial<EntrySummary> = {}): EntrySummary {
  return {
    id: 'entry-report.txt',
    location: { providerId: 'local', uri: 'file:///tmp/report.txt' },
    name: 'report.txt',
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
    ...overrides,
  };
}

function setup(): {
  readonly client: FileViewerClient;
  readonly states: FileViewerState[];
} {
  return {
    client: {
      readFileRange: vi.fn(),
      readGeoFile: vi.fn().mockRejectedValue(new Error('not geographic')),
      readFontInfo: vi.fn(),
      readMail: vi.fn(),
      readExecutable: vi.fn(),
      readCertificates: vi.fn(),
      getImageRendition: vi.fn(),
      readImageMetadata: vi.fn(),
      mediaUrl: vi.fn(),
      // Without a description videos play, or open externally, as they are.
      describeVideo: vi.fn().mockRejectedValue(new Error('not described')),
      readVideoSubtitle: vi.fn(),
      readVideoSegment: vi.fn(),
      resolveLinkTarget: vi.fn(),
      renderPluginPreview: vi.fn(),
      openDocxPreview: vi.fn(),
      readDocxPreviewResource: vi.fn(),
      closeDocxPreview: vi.fn().mockResolvedValue(undefined),
      openPptxPreview: vi.fn(),
      readPptxPreviewPdf: vi.fn(),
      startOperation: vi.fn(),
      closePptxPreview: vi.fn().mockResolvedValue(undefined),
      searchInFile: vi.fn(),
      listDirectory: vi.fn(),
      archiveSummary: vi.fn(),
      gitFileHistory: vi.fn().mockResolvedValue({ commits: [] }),
      openStructuredView: vi.fn(),
      getStructuredViewStatus: vi.fn(),
      updateStructuredView: vi.fn(),
      readStructuredRows: vi.fn(),
      readStructuredJsonWindow: vi.fn(),
      searchStructuredRows: vi.fn(),
      closeStructuredView: vi.fn().mockResolvedValue(undefined),
      openSqliteView: vi.fn(),
      querySqliteView: vi.fn(),
      closeSqliteView: vi.fn().mockResolvedValue(undefined),
    },
    states: [],
  };
}

function textOf(state: FileViewerState | undefined): string | undefined {
  return state !== undefined && state.status === 'ready' && state.content.kind === 'text'
    ? state.content.text
    : undefined;
}

describe('file viewer controller', () => {
  it('shows an image the gallery preloaded without reading the file again', async () => {
    const context = setup();
    const imageEntry = entry({
      id: 'warm',
      location: { providerId: 'local', uri: 'file:///library/warm.png' },
      name: 'warm.png',
      mimeType: 'image/png',
    });
    createFileViewerController({
      client: context.client,
      entry: imageEntry,
      takePreloadedImage: () => Promise.resolve('data:image/png;base64,WARM'),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        status: 'ready',
        content: { kind: 'image', dataUri: 'data:image/png;base64,WARM' },
      }),
    );
    expect(context.client.readFileRange).not.toHaveBeenCalled();
  });

  it('previews a materialized PNG hit whose metadata omitted the extension', async () => {
    const context = setup();
    const location = { providerId: 'local', uri: 'file:///library/page_000.png' };
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [137, 80, 78, 71, 13, 10, 26, 10],
      offset: 0,
      length: 8,
      eof: true,
      probablyBinary: true,
    });
    createFileViewerController({
      client: context.client,
      entry: entry({
        id: 'indexed-page',
        location,
        name: 'page_000.png',
        mimeType: 'image/png',
      }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        status: 'ready',
        content: { kind: 'image', dataUri: expect.stringContaining('data:image/png;base64,') },
      }),
    );
    expect(context.client.readFileRange).toHaveBeenCalledWith(
      { location, offset: 0, length: expect.any(Number) },
      expect.any(AbortSignal),
    );
  });

  it('decodes a UTF-16 log, shows its encoding, and searches and re-reads in the chosen one', async () => {
    const context = setup();
    const text = 'first line\r\nsecond line\r\n';
    const bytes = new Uint8Array(2 + text.length * 2);
    bytes.set([0xff, 0xfe]);
    for (let index = 0; index < text.length; index += 1) {
      bytes[2 + index * 2] = text.charCodeAt(index);
    }
    const location = { providerId: 'local', uri: 'file:///tmp/log.txt' };
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: Array.from(bytes),
      offset: 0,
      length: bytes.length,
      eof: true,
      probablyBinary: false,
    });
    vi.mocked(context.client.searchInFile).mockResolvedValue({
      matches: [{ lineNumber: 2, offset: 26, length: 12 }],
      truncated: false,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ id: 'u16', location, name: 'log.txt', extension: 'txt' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(textOf(context.states.at(-1))).toBe(text));
    expect(context.states.at(-1)).toMatchObject({
      content: { encoding: 'utf-16le', lineEnding: 'crlf', byteOrderMark: true },
    });
    controller.setSearchOptions({ query: 'second' });
    await controller.runSearch();
    expect(context.client.searchInFile).toHaveBeenCalledWith(
      expect.objectContaining({ query: 'second', encoding: 'utf-16le' }),
      expect.any(AbortSignal),
    );
    controller.setTextEncoding('windows-1252');
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { encoding: 'windows-1252', encodingPicked: true },
      }),
    );
  });

  it('shows a .pem file as its certificates, never as raw text (task 0520)', async () => {
    const context = setup();
    vi.mocked(context.client.readCertificates).mockResolvedValue({
      certificates: [],
      hasPrivateKey: true,
      password: 'notNeeded',
      truncated: false,
    });
    createFileViewerController({
      client: context.client,
      entry: entry({
        location: { providerId: 'local', uri: 'file:///library/cert.pem' },
        name: 'cert.pem',
        extension: 'pem',
        mimeType: 'application/x-pem-file',
      }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        status: 'ready',
        content: { kind: 'document', document: { type: 'certificate' } },
      }),
    );
    expect(context.client.readFileRange).not.toHaveBeenCalled();
  });

  it('reports an unavailable materialized image as a read error, not an unsupported format', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockRejectedValue(
      new Error('Synthetic source file is unavailable'),
    );
    createFileViewerController({
      client: context.client,
      entry: entry({
        location: { providerId: 'local', uri: 'file:///library/page_000.png' },
        name: 'page_000.png',
        mimeType: 'image/png',
      }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        status: 'error',
        message: 'Synthetic source file is unavailable',
      }),
    );
  });

  it('shows the first PPTX slide before the complete presentation is ready', async () => {
    const context = setup();
    let resolveFullPdf:
      | ((chunk: Awaited<ReturnType<FileViewerClient['readPptxPreviewPdf']>>) => void)
      | undefined;
    const fullPdf = new Promise<Awaited<ReturnType<FileViewerClient['readPptxPreviewPdf']>>>(
      (resolve) => {
        resolveFullPdf = resolve;
      },
    );
    vi.mocked(context.client.openPptxPreview).mockResolvedValue({
      sessionId: 'pptx-session',
      sourceRevision: 'r1',
      sourceBytes: 4096,
      slideCount: 3,
      firstPagePdf: [37, 80, 68, 70],
    });
    vi.mocked(context.client.readPptxPreviewPdf).mockReturnValue(fullPdf);
    const cleanupFirstPage = vi.fn();
    vi.mocked(loadPdfDocument)
      .mockResolvedValueOnce({ numPages: 1, cleanup: cleanupFirstPage } as never)
      .mockResolvedValueOnce({ numPages: 5, cleanup: vi.fn() } as never);

    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'briefing.pptx', extension: 'pptx' }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { kind: 'pdf', pageCount: 1, currentPage: 1 },
      }),
    );
    resolveFullPdf?.({
      data: [37, 80, 68, 70, 45],
      offset: 0,
      length: 5,
      eof: true,
      probablyBinary: true,
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { kind: 'pdf', pageCount: 5, currentPage: 1 },
      }),
    );
    expect(cleanupFirstPage).toHaveBeenCalledOnce();
  });

  it('loads rendered PPTX PDF bytes through bounded ranges and reuses the PDF viewer', async () => {
    const context = setup();
    vi.mocked(loadPdfDocument).mockClear();
    vi.mocked(context.client.openPptxPreview).mockResolvedValue({
      sessionId: 'pptx-session',
      sourceRevision: 'r1',
      sourceBytes: 4096,
      slideCount: 3,
      firstPagePdf: [37, 80, 68, 70],
    });
    vi.mocked(context.client.readPptxPreviewPdf)
      .mockResolvedValueOnce({
        data: new Array(1024 * 1024).fill(1),
        offset: 0,
        length: 1024 * 1024,
        eof: false,
        probablyBinary: true,
      })
      .mockResolvedValueOnce({
        data: [2, 3],
        offset: 1024 * 1024,
        length: 2,
        eof: true,
      });

    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'briefing.pptx', extension: 'pptx' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { kind: 'pdf', pageCount: 3, currentPage: 1 },
      }),
    );
    expect(context.client.readPptxPreviewPdf).toHaveBeenNthCalledWith(
      1,
      { sessionId: 'pptx-session', offset: 0, length: 1024 * 1024 },
      expect.any(AbortSignal),
    );
    expect(context.client.readPptxPreviewPdf).toHaveBeenNthCalledWith(
      2,
      { sessionId: 'pptx-session', offset: 1024 * 1024, length: 1024 * 1024 },
      expect.any(AbortSignal),
    );
    expect(loadPdfDocument).toHaveBeenCalledTimes(2);
    controller.dispose();
    expect(context.client.closePptxPreview).toHaveBeenCalledWith({ sessionId: 'pptx-session' });
  });

  it('retains external-open fallback when PPTX rendering exceeds a budget', async () => {
    const context = setup();
    vi.mocked(context.client.openPptxPreview).mockRejectedValue(
      new Error('Rendered PDF exceeds the output budget'),
    );

    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'oversized.pptx', extension: 'pptx' }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: {
          kind: 'pptxExternal',
          message: 'Rendered PDF exceeds the output budget',
        },
      }),
    );
  });

  it('closes the PPTX session and falls back when the rendered PDF cannot be read', async () => {
    const context = setup();
    vi.mocked(context.client.openPptxPreview).mockResolvedValue({
      sessionId: 'pptx-session',
      sourceRevision: 'r1',
      sourceBytes: 1024,
      slideCount: 3,
      firstPagePdf: [37, 80, 68, 70],
    });
    vi.mocked(context.client.readPptxPreviewPdf).mockRejectedValue(
      new Error('The presentation changed'),
    );
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'briefing.pptx', extension: 'pptx' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { kind: 'pptxExternal', message: 'The presentation changed' },
      }),
    );
    expect(context.client.closePptxPreview).toHaveBeenCalledWith({ sessionId: 'pptx-session' });
  });

  it('loads and sanitizes a DOCX content preview with separately fetched images', async () => {
    const context = setup();
    vi.mocked(context.client.openDocxPreview).mockResolvedValue({
      sessionId: 'docx-session',
      sourceRevision: 'r1',
      sourceBytes: 2048,
      html: '<h1>Report</h1><p>Body</p><img src="media/image1.png"><script>evil()</script>',
      resources: [
        {
          resourceId: 'image-1',
          source: 'media/image1.png',
          mediaType: 'image/png',
          byteLength: 4,
        },
      ],
      omittedFeatures: ['exact pagination', 'tracked changes'],
    });
    vi.mocked(context.client.readDocxPreviewResource).mockResolvedValue({
      data: [137, 80, 78, 71],
      mediaType: 'image/png',
    });

    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.docx', extension: 'docx' }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: {
          kind: 'docx',
          html: expect.stringContaining('data:image/png;base64,'),
          plainText: expect.stringContaining('Report'),
          omittedFeatures: ['exact pagination', 'tracked changes'],
        },
      }),
    );
    expect((context.states.at(-1) as { content: { html: string } }).content.html).not.toContain(
      'script',
    );
    controller.dispose();
    expect(context.client.closeDocxPreview).toHaveBeenCalledWith({ sessionId: 'docx-session' });
  });

  it('shows an external-application fallback when bounded DOCX parsing fails', async () => {
    const context = setup();
    vi.mocked(context.client.openDocxPreview).mockRejectedValue(
      new Error('DOCX preview exceeds the expanded ZIP budget'),
    );

    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'bomb.docx', extension: 'docx' }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: {
          kind: 'docxExternal',
          message: 'DOCX preview exceeds the expanded ZIP budget',
        },
      }),
    );
  });

  it('loads an archive summary for the selected archive file', async () => {
    const context = setup();
    vi.mocked(context.client.archiveSummary).mockResolvedValue({
      format: 'zip',
      fileCount: 3,
      directoryCount: 2,
      uncompressedSize: 4_096,
      compressedSize: 512,
    });
    createFileViewerController({
      client: context.client,
      entry: entry({
        name: 'bundle.zip',
        extension: 'zip',
        location: { providerId: 'local', uri: 'file:///tmp/bundle.zip' },
      }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.client.archiveSummary).toHaveBeenCalledWith(
      { location: { providerId: 'local', uri: 'file:///tmp/bundle.zip' } },
      expect.any(AbortSignal),
    );
    expect(context.states.at(-1)).toMatchObject({
      content: {
        kind: 'archiveSummary',
        format: 'zip',
        fileCount: 3,
        directoryCount: 2,
        uncompressedSize: 4_096,
        compressedSize: 512,
      },
    });
  });

  it('searches and navigates sanitized DOCX content without a backend file search', async () => {
    const context = setup();
    vi.mocked(context.client.openDocxPreview).mockResolvedValue({
      sessionId: 'docx-session',
      sourceRevision: 'r1',
      sourceBytes: 32,
      html: '<h1>Report</h1><p>Another report</p>',
      resources: [],
      omittedFeatures: [],
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.docx', extension: 'docx' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.setSearchOptions({ query: 'report' });
    await controller.runSearch();
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'docx', html: expect.stringContaining('fm-document-search-match-active') },
      search: { currentMatchIndex: 0 },
    });
    expect(
      (context.states.at(-1) as { search: { matches: readonly unknown[] } }).search.matches,
    ).toHaveLength(2);

    await controller.goToNextMatch();
    expect(context.states.at(-1)).toMatchObject({
      content: {
        kind: 'docx',
        html: expect.stringMatching(/Another <mark class="fm-document-search-match-active">report/),
      },
      search: { currentMatchIndex: 1 },
    });
    expect(context.client.searchInFile).not.toHaveBeenCalled();

    controller.setSearchOptions({ query: '' });
    expect((context.states.at(-1) as { content: { html: string } }).content.html).not.toContain(
      '<mark',
    );
  });

  it('copies DOCX text and computes metadata from the complete bounded document', async () => {
    const context = setup();
    vi.mocked(context.client.openDocxPreview).mockResolvedValue({
      sessionId: 'docx-session',
      sourceRevision: 'r1',
      sourceBytes: 32,
      html: '<h1>Report</h1><p>First line<br>Second line</p>',
      resources: [],
      omittedFeatures: [],
    });
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.docx', extension: 'docx', size: 32 }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.copyContent();
    controller.toggleMetadataPanel();

    expect(writeText).toHaveBeenCalledWith('ReportFirst lineSecond line');
    expect(context.states.at(-1)).toMatchObject({
      metadataPanelOpen: true,
      metadata: {
        kind: 'text',
        sizeBytes: 32,
        characterCount: 27,
      },
    });
  });

  it('cancels archive summary loading when the viewer is disposed', async () => {
    const context = setup();
    let requestSignal: AbortSignal | undefined;
    vi.mocked(context.client.archiveSummary).mockImplementation((_request, signal) => {
      requestSignal = signal;
      return new Promise(() => undefined);
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'bundle.zip', extension: 'zip' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(requestSignal).toBeDefined());

    controller.dispose();

    expect(requestSignal?.aborted).toBe(true);
  });

  it('loads the first text window immediately on creation', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [104, 105],
      offset: 0,
      length: 2,
      eof: true,
    });
    createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states[0]).toEqual({ status: 'loading', entry: entry() });
    expect(textOf(context.states.at(-1))).toBe('hi');
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'text', windowOffset: 0, atStart: true, atEnd: true },
    });
  });

  it('shows a hex window when the first chunk sniffs as binary and pages through the file', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [0, 1, 2],
      offset: 0,
      length: 3,
      eof: true,
      probablyBinary: true,
    });
    createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        status: 'ready',
        content: {
          kind: 'hex',
          windowOffset: 0,
          windowEnd: 3,
          bytes: new Uint8Array([0, 1, 2]),
          atStart: true,
          atEnd: true,
        },
      }),
    );
  });

  it('loads the requested hex page and keeps absolute offsets', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange)
      .mockResolvedValueOnce({
        data: new Array(TEXT_WINDOW_BYTES).fill(0),
        offset: 0,
        length: TEXT_WINDOW_BYTES,
        eof: false,
        probablyBinary: true,
      })
      .mockResolvedValueOnce({
        data: [9, 8],
        offset: TEXT_WINDOW_BYTES,
        length: 2,
        eof: true,
        probablyBinary: true,
      });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ size: TEXT_WINDOW_BYTES + 2 }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.loadTextPage(1);

    expect(context.client.readFileRange).toHaveBeenLastCalledWith(
      { location: expect.anything(), offset: TEXT_WINDOW_BYTES, length: TEXT_WINDOW_BYTES },
      expect.anything(),
    );
    expect(context.states.at(-1)).toMatchObject({
      content: {
        kind: 'hex',
        windowOffset: TEXT_WINDOW_BYTES,
        windowEnd: TEXT_WINDOW_BYTES + 2,
        bytes: new Uint8Array([9, 8]),
        atStart: false,
        atEnd: true,
      },
    });
  });

  it('ends a text page at a paragraph break and numbers the pages as they move', async () => {
    const context = setup();
    const head = `${'a'.repeat(40_000)}\n\n${'b'.repeat(TEXT_WINDOW_BYTES - 40_002)}`;
    const headBytes = Array.from(new TextEncoder().encode(head));
    vi.mocked(context.client.readFileRange)
      .mockResolvedValueOnce({
        data: headBytes,
        offset: 0,
        length: headBytes.length,
        eof: false,
        probablyBinary: false,
      })
      .mockResolvedValueOnce({
        data: Array.from(new TextEncoder().encode('c'.repeat(10))),
        offset: 40_002,
        length: 10,
        eof: true,
        probablyBinary: false,
      });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ size: TEXT_WINDOW_BYTES + 10 }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'text', page: 1, windowOffset: 0, windowEnd: 40_002, atEnd: false },
    });

    await controller.loadMore();

    expect(context.client.readFileRange).toHaveBeenLastCalledWith(
      { location: expect.anything(), offset: 40_002, length: TEXT_WINDOW_BYTES },
      expect.anything(),
    );
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'text', page: 2, windowOffset: 40_002, windowEnd: 40_012, atEnd: true },
    });
  });

  it('keeps long embedded images intact when navigating Markdown pages', async () => {
    const context = setup();
    const image = `![image](data:image/png;base64,${'A'.repeat(TEXT_WINDOW_BYTES * 2)})`;
    const source = `${'a'.repeat(TEXT_WINDOW_BYTES - 20)}\n${image}\n${'b'.repeat(TEXT_WINDOW_BYTES)}\nend`;
    const bytes = new TextEncoder().encode(source);
    vi.mocked(context.client.readFileRange).mockImplementation(async ({ offset, length }) => {
      const part = bytes.slice(offset, offset + length);
      return {
        data: Array.from(part),
        offset,
        length: part.length,
        eof: offset + part.length >= bytes.length,
        probablyBinary: false,
      };
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'image.md', extension: 'md', size: bytes.length }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    await controller.loadTextPage(2);
    expect(textOf(context.states.at(-1))).toContain('end');
    await controller.loadPrevious();
    await controller.loadPrevious();
    expect(textOf(context.states.at(-1))?.includes(image)).toBe(true);
    await controller.loadTextPage(0);
    await controller.loadMore();
    expect(textOf(context.states.at(-1))?.startsWith('b')).toBe(true);
    vi.mocked(context.client.searchInFile).mockResolvedValue({
      matches: [{ offset: bytes.length - 3, length: 3, lineNumber: 4 }],
      truncated: false,
    });
    controller.setSearchOptions({ query: 'end' });
    await controller.runSearch();
    expect(context.states.at(-1)).toMatchObject({
      content: { page: 3, highlightLength: 3, atEnd: true },
    });
    await controller.loadPrevious();
    await controller.loadPrevious();
    expect(textOf(context.states.at(-1))?.includes(image)).toBe(true);
  });

  it('does not count embedded image data toward Markdown page size', async () => {
    const context = setup();
    const source = `# Document\n![image](data:image/jpeg;base64,${'A'.repeat(240_000)})\nThe end.`;
    const bytes = new TextEncoder().encode(source);
    vi.mocked(context.client.readFileRange).mockImplementation(async ({ offset, length }) => {
      const part = bytes.slice(offset, offset + length);
      return {
        data: Array.from(part),
        offset,
        length: part.length,
        eof: offset + part.length >= bytes.length,
      };
    });
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'image.md', extension: 'md', size: bytes.length }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(textOf(context.states.at(-1)) === source).toBe(true);
    expect(context.states.at(-1)).toMatchObject({
      content: { page: 1, pageCount: 1, atEnd: true },
    });
  });

  it('reconstructs Markdown pages after older pages leave the cache', async () => {
    const context = setup();
    const lines = Array.from(
      { length: 7 },
      (_, index) => `${index}${'x'.repeat(TEXT_WINDOW_BYTES - 2)}\n`,
    );
    const bytes = new TextEncoder().encode(lines.join(''));
    vi.mocked(context.client.readFileRange).mockImplementation(async ({ offset, length }) => {
      const part = bytes.slice(offset, offset + length);
      return {
        data: Array.from(part),
        offset,
        length: part.length,
        eof: offset + part.length >= bytes.length,
      };
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'large.md', extension: 'md', size: bytes.length }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states.at(-1)).toMatchObject({ content: { page: 1, pageCount: 7 } });
    await controller.loadTextPage(6);
    expect(textOf(context.states.at(-1))).toBe(lines[6]);
    await controller.loadTextPage(1);
    expect(textOf(context.states.at(-1))).toBe(lines[1]);
    await controller.loadPrevious();
    expect(textOf(context.states.at(-1))).toBe(lines[0]);
  });

  describe('sqlite databases', () => {
    const database = () => entry({ name: 'shop.sqlite', extension: 'sqlite' });
    const opened = {
      sessionId: 'session-1',
      sourceBytes: 4096,
      sqliteVersion: '3.50.0',
      objects: [
        { name: 'orders', kind: 'table' as const, columns: [] },
        { name: 'users', kind: 'table' as const, columns: [] },
      ],
    };
    const page = (names: readonly string[], totalRows?: number) => ({
      columns: ['name'],
      rows: names.map((name) => [{ valueType: 'text' as const, text: name, truncated: false }]),
      offset: 0,
      hasMore: false,
      truncated: false,
      elapsedMs: 1,
      ...(totalRows === undefined ? {} : { totalRows }),
    });

    function sqliteContent(state: FileViewerState | undefined) {
      return state?.status === 'ready' && state.content.kind === 'sqlite'
        ? state.content
        : undefined;
    }

    it('opens the first table and loads its first page', async () => {
      const context = setup();
      vi.mocked(context.client.openSqliteView).mockResolvedValue(opened);
      vi.mocked(context.client.querySqliteView).mockResolvedValue(page(['Ada'], 1));
      createFileViewerController({
        client: context.client,
        entry: database(),
        update: (state) => context.states.push(state),
      });

      await vi.waitFor(() =>
        expect(sqliteContent(context.states.at(-1))?.data.result?.rows).toHaveLength(1),
      );
      const content = sqliteContent(context.states.at(-1));
      expect(content?.selected).toBe('orders');
      expect(content?.data.totalRows).toBe(1);
      expect(context.client.querySqliteView).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: 'session-1',
          offset: 0,
          source: expect.objectContaining({ type: 'browse', object: 'orders', search: '' }),
        }),
        expect.anything(),
      );
      expect(context.client.readFileRange).not.toHaveBeenCalled();
    });

    it('falls back to the hex/text view when the file is not a database', async () => {
      const context = setup();
      vi.mocked(context.client.openSqliteView).mockRejectedValue(
        new Error('not a SQLite database'),
      );
      vi.mocked(context.client.readFileRange).mockResolvedValue({
        data: [104, 105],
        offset: 0,
        length: 2,
        eof: true,
      });
      createFileViewerController({
        client: context.client,
        entry: database(),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({
          status: 'ready',
          content: { kind: 'text', text: 'hi' },
        }),
      );
    });

    it('shows other open failures instead of silently falling back to raw bytes', async () => {
      const context = setup();
      vi.mocked(context.client.openSqliteView).mockRejectedValue(
        new Error('too many open database views; close one first'),
      );
      createFileViewerController({
        client: context.client,
        entry: database(),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({
          status: 'error',
          message: expect.stringContaining('too many open database views'),
        }),
      );
      expect(context.client.readFileRange).not.toHaveBeenCalled();
    });

    it('debounces search typing into a single query and resets paging', async () => {
      vi.useFakeTimers();
      try {
        const context = setup();
        vi.mocked(context.client.openSqliteView).mockResolvedValue(opened);
        vi.mocked(context.client.querySqliteView).mockResolvedValue(page(['Ada'], 1));
        const controller = createFileViewerController({
          client: context.client,
          entry: database(),
          update: (state) => context.states.push(state),
        });
        await vi.advanceTimersByTimeAsync(0);
        vi.mocked(context.client.querySqliteView).mockClear();

        controller.updateSqliteBrowse({ search: 'a' });
        controller.updateSqliteBrowse({ search: 'ad' });
        controller.updateSqliteBrowse({ search: 'ada' });
        expect(sqliteContent(context.states.at(-1))?.search).toBe('ada');
        expect(context.client.querySqliteView).not.toHaveBeenCalled();

        await vi.advanceTimersByTimeAsync(300);
        expect(context.client.querySqliteView).toHaveBeenCalledTimes(1);
        expect(context.client.querySqliteView).toHaveBeenCalledWith(
          expect.objectContaining({
            offset: 0,
            source: expect.objectContaining({ search: 'ada' }),
          }),
          expect.anything(),
        );
      } finally {
        vi.useRealTimers();
      }
    });

    it('keeps the first page total while paging and ignores stale responses', async () => {
      const context = setup();
      vi.mocked(context.client.openSqliteView).mockResolvedValue(opened);
      vi.mocked(context.client.querySqliteView).mockResolvedValueOnce(page(['A'], 250));
      const controller = createFileViewerController({
        client: context.client,
        entry: database(),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() =>
        expect(sqliteContent(context.states.at(-1))?.data.totalRows).toBe(250),
      );

      vi.mocked(context.client.querySqliteView).mockResolvedValueOnce({
        ...page(['B']),
        offset: 100,
      });
      controller.loadSqlitePage('data', 100);
      await vi.waitFor(() =>
        expect(sqliteContent(context.states.at(-1))?.data.result?.offset).toBe(100),
      );
      expect(sqliteContent(context.states.at(-1))?.data.totalRows).toBe(250);

      let releaseSlow: (value: ReturnType<typeof page>) => void = () => undefined;
      vi.mocked(context.client.querySqliteView)
        .mockImplementationOnce(
          () =>
            new Promise((resolve) => {
              releaseSlow = resolve;
            }),
        )
        .mockResolvedValueOnce(page(['fast'], 1));
      controller.updateSqliteBrowse({ sort: { column: 'name', descending: false } });
      controller.updateSqliteBrowse({ sort: { column: 'name', descending: true } });
      await vi.waitFor(() =>
        expect(sqliteContent(context.states.at(-1))?.data.result?.rows[0]?.[0]?.text).toBe('fast'),
      );
      releaseSlow(page(['stale'], 9));
      await Promise.resolve();
      expect(sqliteContent(context.states.at(-1))?.data.result?.rows[0]?.[0]?.text).toBe('fast');
    });

    it('shows SQL errors in the console and closes the session on dispose', async () => {
      const context = setup();
      vi.mocked(context.client.openSqliteView).mockResolvedValue(opened);
      vi.mocked(context.client.querySqliteView).mockResolvedValueOnce(page(['A'], 1));
      const controller = createFileViewerController({
        client: context.client,
        entry: database(),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() =>
        expect(sqliteContent(context.states.at(-1))?.data.result).toBeDefined(),
      );

      vi.mocked(context.client.querySqliteView).mockRejectedValueOnce(
        new Error('only read-only statements are allowed'),
      );
      controller.setSqliteTab('sql');
      controller.setSqliteSql('DELETE FROM orders');
      controller.runSqliteSql();
      await vi.waitFor(() =>
        expect(sqliteContent(context.states.at(-1))?.sqlRun.error).toContain('read-only'),
      );
      expect(sqliteContent(context.states.at(-1))?.data.result).toBeDefined();

      controller.dispose();
      expect(context.client.closeSqliteView).toHaveBeenCalledWith({ sessionId: 'session-1' });
    });
  });

  describe('plugin previews', () => {
    const route = { pluginId: 'example.preview', extensions: ['torrent'] };
    const torrent = () => entry({ name: 'a.torrent', extension: 'torrent' });

    it('renders an unclaimed extension through the plugin and sanitizes html', async () => {
      const context = setup();
      vi.mocked(context.client.renderPluginPreview).mockResolvedValue({
        kind: 'html',
        body: '<p onclick="x()">hi</p><script>alert(1)</script>',
        truncated: true,
      });
      createFileViewerController({
        client: context.client,
        entry: torrent(),
        previewPlugins: [route],
        update: (state) => context.states.push(state),
      });

      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({
          status: 'ready',
          content: {
            kind: 'pluginPreview',
            pluginId: 'example.preview',
            format: 'html',
            body: '<p>hi</p>',
            truncated: true,
          },
        }),
      );
      expect(context.client.renderPluginPreview).toHaveBeenCalledWith(
        'example.preview',
        torrent().location,
        expect.anything(),
      );
      expect(context.client.readFileRange).not.toHaveBeenCalled();
    });

    it('falls back to the raw text view when the plugin fails', async () => {
      const context = setup();
      vi.mocked(context.client.renderPluginPreview).mockRejectedValue(new Error('boom'));
      vi.mocked(context.client.readFileRange).mockResolvedValue({
        data: [66, 69, 71, 73, 78],
        offset: 0,
        length: 5,
        eof: true,
      });
      createFileViewerController({
        client: context.client,
        entry: torrent(),
        previewPlugins: [route],
        update: (state) => context.states.push(state),
      });

      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({
          status: 'ready',
          content: { kind: 'text', text: 'BEGIN' },
        }),
      );
    });

    it('lets built-in renderers win for an extension a plugin also claims', async () => {
      const context = setup();
      vi.mocked(context.client.readFileRange).mockResolvedValue({
        data: [104, 105],
        offset: 0,
        length: 2,
        eof: true,
      });
      createFileViewerController({
        client: context.client,
        entry: entry({ name: 'main.rs', extension: 'rs' }),
        previewPlugins: [{ pluginId: 'example.preview', extensions: ['rs'] }],
        update: (state) => context.states.push(state),
      });

      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({ content: { kind: 'text' } }),
      );
      expect(context.client.renderPluginPreview).not.toHaveBeenCalled();
    });
  });

  it('loads a full image as a data URI regardless of size', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange)
      .mockResolvedValueOnce({ data: [1, 2, 3], offset: 0, length: 3, eof: false })
      .mockResolvedValueOnce({ data: [4, 5], offset: 3, length: 2, eof: true });
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'photo.png', extension: 'png' }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'image', zoom: 1, fitToContainer: true },
    });
  });

  it('shows a playlist as a track list and flags targets that do not exist', async () => {
    const context = setup();
    const text = '#EXTM3U\n#EXTINF:60,Here\nhere.mp3\ngone.mp3\nhttp://x.test/stream';
    const bytes = Array.from(new TextEncoder().encode(text));
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: bytes,
      offset: 0,
      length: bytes.length,
      eof: true,
    });
    vi.mocked(context.client.resolveLinkTarget).mockImplementation((location) =>
      location.uri.endsWith('gone.mp3')
        ? Promise.reject(new Error('missing'))
        : Promise.resolve(entry({ name: 'here.mp3' })),
    );
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'mix.m3u8', extension: 'm3u8' }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => {
      const last = context.states.at(-1);
      expect(last?.status === 'ready' && last.content.kind === 'playlist').toBe(true);
      if (last?.status !== 'ready' || last.content.kind !== 'playlist') return;
      expect(last.content.tracks.map((track) => track.status)).toEqual([
        'found',
        'missing',
        'remote',
      ]);
    });
    const last = context.states.at(-1);
    if (last?.status === 'ready' && last.content.kind === 'playlist') {
      expect(last.content.tracks[0]).toMatchObject({ title: 'Here', durationSeconds: 60 });
    }
  });

  it('streams a video through the seekable media URL without reading file bytes', async () => {
    const context = setup();
    vi.mocked(context.client.mediaUrl).mockResolvedValue('/api/v1/media?location=clip');
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'clip.mp4', extension: 'mp4', size: 8 * 1024 ** 3 }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'video', src: '/api/v1/media?location=clip' },
    });
    expect(context.client.readFileRange).not.toHaveBeenCalled();
  });

  it('streams audio through the seekable media URL', async () => {
    const context = setup();
    vi.mocked(context.client.mediaUrl).mockResolvedValue('/api/v1/media?location=song');
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'song.flac', extension: 'flac' }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'audio', src: '/api/v1/media?location=song' },
    });
    expect(context.client.readFileRange).not.toHaveBeenCalled();
  });

  it('unlocks the media location before asking for the streaming URL', async () => {
    const context = setup();
    const order: string[] = [];
    vi.mocked(context.client.mediaUrl).mockImplementation(() => {
      order.push('url');
      return Promise.resolve('/api/v1/media?location=x');
    });
    const prepareMedia = vi.fn(() => {
      order.push('prepare');
      return Promise.resolve();
    });
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'song.mp3', extension: 'mp3' }),
      prepareMedia,
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(order).toEqual(['prepare', 'url']);
  });

  it('reports an error when the media location cannot be unlocked', async () => {
    const context = setup();
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'song.mp3', extension: 'mp3' }),
      prepareMedia: () => Promise.reject(new Error('password required')),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('error'));
    expect(context.client.mediaUrl).not.toHaveBeenCalled();
  });

  it('keeps MKV videos external', async () => {
    const context = setup();
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'clip.mkv', extension: 'mkv', size: 3 }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states.at(-1)).toMatchObject({ content: { kind: 'videoExternal' } });
    expect(context.client.mediaUrl).not.toHaveBeenCalled();
  });

  it('replaces the bounded window via loadMore, without re-fetching from the start', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
      data: [104],
      offset: 0,
      length: 1,
      eof: false,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
      data: [105],
      offset: 1,
      length: 1,
      eof: true,
    });
    await controller.loadMore();

    expect(context.client.readFileRange).toHaveBeenLastCalledWith(
      { location: entry().location, offset: 1, length: TEXT_WINDOW_BYTES },
      expect.any(AbortSignal),
    );
    expect(textOf(context.states.at(-1))).toBe('i');
    expect(context.states.at(-1)).toMatchObject({
      content: { windowOffset: 1, windowEnd: 2, atStart: false, atEnd: true },
    });
  });

  it('loads an arbitrary bounded text page selected from pagination', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange)
      .mockResolvedValueOnce({
        data: [104],
        offset: 0,
        length: 1,
        eof: false,
      })
      .mockResolvedValueOnce({
        data: [112],
        offset: 2 * TEXT_WINDOW_BYTES,
        length: 1,
        eof: true,
      });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ size: 2 * TEXT_WINDOW_BYTES + 1 }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.loadTextPage(2);

    expect(context.client.readFileRange).toHaveBeenLastCalledWith(
      {
        location: entry().location,
        offset: 2 * TEXT_WINDOW_BYTES,
        length: TEXT_WINDOW_BYTES,
      },
      expect.any(AbortSignal),
    );
    expect(textOf(context.states.at(-1))).toBe('p');
    expect(context.states.at(-1)).toMatchObject({
      content: {
        windowOffset: 2 * TEXT_WINDOW_BYTES,
        windowEnd: 2 * TEXT_WINDOW_BYTES + 1,
        atEnd: true,
      },
    });
  });

  it('does not loadMore past the end of the file', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [104],
      offset: 0,
      length: 1,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.loadMore();

    expect(context.client.readFileRange).toHaveBeenCalledTimes(1);
  });

  it('opens CSV through the structured session and keeps only one bounded row page', async () => {
    const context = setup();
    vi.mocked(context.client.openStructuredView).mockResolvedValue({
      sessionId: 'csv-session',
      kind: 'table',
      sourceRevision: 'r1',
      sourceBytes: 8_000_000_000,
      randomAccess: true,
      delimiter: ';',
      headerMode: 'firstRow',
      headers: ['name', 'notes'],
      rows: [{ index: 0, cells: ['Ada', 'one\ntwo'] }],
      indexedBytes: 65_536,
      indexedRows: 1,
      indexingComplete: false,
    });
    vi.mocked(context.client.getStructuredViewStatus).mockResolvedValue({
      indexedBytes: 65_536,
      indexedRows: 1,
      indexingComplete: false,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.csv', extension: 'csv' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    expect(context.client.readFileRange).not.toHaveBeenCalled();
    expect(context.states.at(-1)).toMatchObject({
      content: {
        kind: 'structuredTable',
        delimiter: ';',
        headers: ['name', 'notes'],
        rows: [{ index: 0, cells: ['Ada', 'one\ntwo'] }],
      },
    });

    vi.mocked(context.client.readStructuredRows).mockResolvedValue({
      rows: Array.from({ length: 200 }, (_, offset) => ({
        index: 10_000 + offset,
        cells: [`row-${offset}`],
      })),
      indexedRows: 20_000,
      indexingComplete: false,
    });
    await controller.loadStructuredRows(10_000);
    const latest = context.states.at(-1);
    expect(
      latest?.status === 'ready' && latest.content.kind === 'structuredTable'
        ? latest.content.rows.length
        : 0,
    ).toBe(200);
    controller.dispose();
    expect(context.client.closeStructuredView).toHaveBeenCalledWith({ sessionId: 'csv-session' });
  });

  it('loads multi-GB JSON as one bounded token window', async () => {
    const context = setup();
    vi.mocked(context.client.openStructuredView).mockResolvedValue({
      sessionId: 'json-session',
      kind: 'jsonText',
      sourceRevision: 'r1',
      sourceBytes: 4_000_000_000,
      randomAccess: true,
      headerMode: 'none',
      headers: [],
      rows: [],
      indexedBytes: 65_536,
      indexedRows: 0,
      indexingComplete: false,
    });
    vi.mocked(context.client.readStructuredJsonWindow).mockResolvedValue({
      data: Array.from(new TextEncoder().encode('{"city":"Zürich"}')),
      offset: 0,
      eof: false,
      tokens: [{ kind: 'property', start: 1, length: 6 }],
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'huge.json', extension: 'json' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'structuredJson', sourceBytes: 4_000_000_000, atEnd: false },
    });
    expect(context.client.readStructuredJsonWindow).toHaveBeenCalledWith(
      { sessionId: 'json-session', offset: 0, length: TEXT_WINDOW_BYTES },
      expect.any(AbortSignal),
    );
    controller.dispose();
  });

  it('opens .jsonl through the bounded highlighted JSON viewer', async () => {
    const context = setup();
    vi.mocked(context.client.openStructuredView).mockResolvedValue({
      sessionId: 'jsonl-session',
      kind: 'jsonText',
      sourceRevision: 'r1',
      sourceBytes: 900_000,
      randomAccess: true,
      headerMode: 'none',
      headers: [],
      rows: [],
      indexedBytes: 65_536,
      indexedRows: 0,
      indexingComplete: false,
    });
    vi.mocked(context.client.readStructuredJsonWindow).mockResolvedValue({
      data: Array.from(new TextEncoder().encode('{"message":"a very long record"}\n')),
      offset: 0,
      eof: true,
      tokens: [
        { kind: 'property', start: 1, length: 9 },
        { kind: 'string', start: 11, length: 20 },
      ],
    });

    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'events.jsonl', extension: 'jsonl' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    expect(context.client.openStructuredView).toHaveBeenCalledWith(
      expect.objectContaining({ format: 'json' }),
      expect.any(AbortSignal),
    );
    expect(context.states.at(-1)).toMatchObject({ content: { kind: 'structuredJson' } });
  });

  it('opens a workbook in the shared table and switches its selected sheet in place', async () => {
    const context = setup();
    vi.mocked(context.client.openStructuredView).mockResolvedValue({
      sessionId: 'excel-session',
      kind: 'table',
      sourceRevision: 'r1',
      sourceBytes: 20_000,
      randomAccess: true,
      headerMode: 'none',
      headers: ['A'],
      rows: [{ index: 0, cells: ['Summary'] }],
      sheets: [
        { name: 'Summary', rowCount: 1, columnCount: 1 },
        { name: 'Details', rowCount: 3, columnCount: 1 },
      ],
      selectedSheet: 'Summary',
      indexedBytes: 20_000,
      indexedRows: 1,
      totalRows: 1,
      indexingComplete: true,
    });
    vi.mocked(context.client.updateStructuredView).mockResolvedValue({
      sessionId: 'excel-session',
      kind: 'table',
      sourceRevision: 'r1',
      sourceBytes: 20_000,
      randomAccess: true,
      headerMode: 'none',
      headers: ['A'],
      rows: [
        { index: 0, cells: ['Details'] },
        { index: 1, cells: [] },
        { index: 2, cells: ['Sparse'] },
      ],
      sheets: [
        { name: 'Summary', rowCount: 1, columnCount: 1 },
        { name: 'Details', rowCount: 3, columnCount: 1 },
      ],
      selectedSheet: 'Details',
      indexedBytes: 20_000,
      indexedRows: 3,
      totalRows: 3,
      indexingComplete: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.xlsx', extension: 'xlsx' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'structuredTable', selectedSheet: 'Summary' },
    });
    await controller.selectStructuredSheet('Details');
    expect(context.client.updateStructuredView).toHaveBeenCalledWith(
      { sessionId: 'excel-session', selectedSheet: 'Details' },
      expect.any(AbortSignal),
    );
    expect(context.states.at(-1)).toMatchObject({
      content: {
        selectedSheet: 'Details',
        rows: [
          { index: 0, cells: ['Details'] },
          { index: 1, cells: [] },
          { index: 2, cells: ['Sparse'] },
        ],
      },
    });
  });

  it('uses structured search matches as the active table rows and restores rows when cleared', async () => {
    const context = setup();
    vi.mocked(context.client.openStructuredView).mockResolvedValue({
      sessionId: 'csv-session',
      kind: 'table',
      sourceRevision: 'r1',
      sourceBytes: 800_000,
      randomAccess: true,
      delimiter: ',',
      headerMode: 'firstRow',
      headers: ['name'],
      rows: [
        { index: 0, cells: ['Ada'] },
        { index: 1, cells: ['Grace'] },
      ],
      indexedBytes: 800_000,
      indexedRows: 2,
      totalRows: 2,
      indexingComplete: true,
    });
    vi.mocked(context.client.searchStructuredRows).mockResolvedValue({
      matches: [{ index: 1, cells: ['Grace'] }],
      indexingComplete: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'people.csv', extension: 'csv' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.searchStructuredRows('Grace');
    expect(context.states.at(-1)).toMatchObject({
      content: { rows: [{ index: 0, cells: ['Grace'] }], indexedRows: 1 },
    });

    vi.mocked(context.client.readStructuredRows).mockResolvedValue({
      rows: [
        { index: 0, cells: ['Ada'] },
        { index: 1, cells: ['Grace'] },
      ],
      indexedRows: 2,
      totalRows: 2,
      indexingComplete: true,
    });
    await controller.searchStructuredRows('');
    expect(context.states.at(-1)).toMatchObject({
      content: {
        rows: [
          { index: 0, cells: ['Ada'] },
          { index: 1, cells: ['Grace'] },
        ],
        indexedRows: 2,
      },
    });
  });

  it('sorts a fully indexed bounded CSV by a selected column', async () => {
    const context = setup();
    vi.mocked(context.client.openStructuredView).mockResolvedValue({
      sessionId: 'csv-session',
      kind: 'table',
      sourceRevision: 'r1',
      sourceBytes: 800_000,
      randomAccess: true,
      delimiter: ',',
      headerMode: 'firstRow',
      headers: ['name'],
      rows: [
        { index: 0, cells: ['Grace'] },
        { index: 1, cells: ['Ada'] },
      ],
      indexedBytes: 800_000,
      indexedRows: 2,
      totalRows: 2,
      indexingComplete: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'people.csv', extension: 'csv' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.sortStructuredRows(0);
    expect(context.states.at(-1)).toMatchObject({
      content: {
        rows: [
          { index: 0, cells: ['Ada'] },
          { index: 1, cells: ['Grace'] },
        ],
        sortColumn: 0,
        sortDirection: 'ascending',
      },
    });

    await controller.sortStructuredRows(0);
    expect(context.states.at(-1)).toMatchObject({
      content: {
        rows: [
          { index: 0, cells: ['Grace'] },
          { index: 1, cells: ['Ada'] },
        ],
        sortColumn: 0,
        sortDirection: 'descending',
      },
    });

    vi.mocked(context.client.readStructuredRows).mockResolvedValue({
      rows: [
        { index: 0, cells: ['Grace'] },
        { index: 1, cells: ['Ada'] },
      ],
      indexedRows: 2,
      totalRows: 2,
      indexingComplete: true,
    });
    await controller.sortStructuredRows(0);
    expect(context.states.at(-1)).toMatchObject({
      content: {
        rows: [
          { index: 0, cells: ['Grace'] },
          { index: 1, cells: ['Ada'] },
        ],
      },
    });
    expect(context.states.at(-1)).not.toMatchObject({
      content: { sortColumn: expect.anything(), sortDirection: expect.anything() },
    });
  });

  it('sorts populated spreadsheet cells before blank cells in ascending order', async () => {
    const context = setup();
    vi.mocked(context.client.openStructuredView).mockResolvedValue({
      sessionId: 'excel-session',
      kind: 'table',
      sourceRevision: 'r1',
      sourceBytes: 800_000,
      randomAccess: true,
      headerMode: 'none',
      headers: ['A'],
      rows: [
        { index: 0, cells: [] },
        { index: 1, cells: ['Zulu'] },
        { index: 2, cells: ['Alpha'] },
        { index: 3, cells: [] },
      ],
      sheets: [{ name: 'Sheet1', rowCount: 4, columnCount: 1 }],
      selectedSheet: 'Sheet1',
      indexedBytes: 800_000,
      indexedRows: 4,
      totalRows: 4,
      indexingComplete: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'people.xlsx', extension: 'xlsx' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.sortStructuredRows(0);

    expect(context.states.at(-1)).toMatchObject({
      content: {
        rows: [
          { index: 0, cells: ['Alpha'] },
          { index: 1, cells: ['Zulu'] },
          { index: 2, cells: [] },
          { index: 3, cells: [] },
        ],
        sortDirection: 'ascending',
      },
    });
  });

  it('runs a search and jumps to the first match', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
      data: Array.from('start\n', (char) => char.charCodeAt(0)),
      offset: 0,
      length: 6,
      eof: false,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    vi.mocked(context.client.searchInFile).mockResolvedValue({
      matches: [{ offset: 40_000, length: 3, lineNumber: 1200 }],
      truncated: false,
    });
    const expectedWindowOffset = 40_000 - TEXT_WINDOW_BYTES / 2;
    vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
      data: Array.from('...cat...', (char) => char.charCodeAt(0)),
      offset: expectedWindowOffset,
      length: 9,
      eof: false,
    });
    controller.setSearchOptions({ query: 'cat' });
    await controller.runSearch();

    expect(context.client.searchInFile).toHaveBeenCalledWith(
      {
        location: entry().location,
        query: 'cat',
        regex: false,
        caseSensitive: false,
        wholeWord: false,
      },
      expect.any(AbortSignal),
    );
    const last = context.states.at(-1);
    expect(last).toMatchObject({
      status: 'ready',
      content: { windowOffset: expectedWindowOffset, highlightOffset: 9, highlightLength: 0 },
      search: {
        matches: [{ offset: 40_000, length: 3, lineNumber: 1200 }],
        currentMatchIndex: 0,
      },
    });
  });

  it('converts the match byte offset to a character offset when multi-byte text precedes it', async () => {
    // "café — cat": byte offset of "cat" is 10 (é=2 bytes, — =3 bytes), but its character offset
    // is only 7 - using the raw byte offset directly (the bug) would highlight 3 characters late.
    const fileText = 'café — cat';
    const fileBytes = new TextEncoder().encode(fileText);
    const matchOffset = fileBytes.indexOf('c'.charCodeAt(0), 8); // byte offset of "cat"
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
      data: Array.from(fileBytes),
      offset: 0,
      length: fileBytes.length,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    vi.mocked(context.client.searchInFile).mockResolvedValue({
      matches: [{ offset: matchOffset, length: 3, lineNumber: 1 }],
      truncated: false,
    });
    vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
      data: Array.from(fileBytes),
      offset: 0,
      length: fileBytes.length,
      eof: true,
    });
    controller.setSearchOptions({ query: 'cat' });
    await controller.runSearch();

    const last = context.states.at(-1);
    expect(last).toMatchObject({
      status: 'ready',
      content: {
        windowOffset: 0,
        highlightOffset: fileText.indexOf('cat'),
        highlightLength: 3,
      },
    });
  });

  it('runs a debounced search automatically as the query is edited, without requiring runSearch', async () => {
    vi.useFakeTimers();
    try {
      const context = setup();
      vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
        data: Array.from('start\n', (char) => char.charCodeAt(0)),
        offset: 0,
        length: 6,
        eof: false,
      });
      const controller = createFileViewerController({
        client: context.client,
        entry: entry(),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'), {
        timeout: 1000,
        interval: 1,
      });

      vi.mocked(context.client.searchInFile).mockResolvedValue({ matches: [], truncated: false });
      controller.setSearchOptions({ query: 'cat' });
      expect(context.client.searchInFile).not.toHaveBeenCalled();

      await vi.advanceTimersByTimeAsync(200);
      expect(context.client.searchInFile).toHaveBeenCalledTimes(1);
      expect(context.client.searchInFile).toHaveBeenCalledWith(
        {
          location: entry().location,
          query: 'cat',
          regex: false,
          caseSensitive: false,
          wholeWord: false,
        },
        expect.any(AbortSignal),
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it('clears stale matches immediately once the query is emptied, without waiting on the debounce', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
      data: Array.from('start\n', (char) => char.charCodeAt(0)),
      offset: 0,
      length: 6,
      eof: false,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.setSearchOptions({
      query: '',
    });
    const last = context.states.at(-1);
    expect(last).toMatchObject({ search: { query: '', matches: [] } });
  });

  it('wraps around when navigating past the last match', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValueOnce({
      data: [1],
      offset: 0,
      length: 1,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    vi.mocked(context.client.searchInFile).mockResolvedValue({
      matches: [
        { offset: 10, length: 1, lineNumber: 1 },
        { offset: 20, length: 1, lineNumber: 2 },
      ],
      truncated: false,
    });
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1],
      offset: 0,
      length: 1,
      eof: true,
    });
    controller.setSearchOptions({ query: 'x' });
    await controller.runSearch();
    expect(context.states.at(-1)).toMatchObject({ search: { currentMatchIndex: 0 } });

    await controller.goToNextMatch();
    expect(context.states.at(-1)).toMatchObject({ search: { currentMatchIndex: 1 } });

    await controller.goToNextMatch();
    expect(context.states.at(-1)).toMatchObject({ search: { currentMatchIndex: 0 } });

    await controller.goToPreviousMatch();
    expect(context.states.at(-1)).toMatchObject({ search: { currentMatchIndex: 1 } });
  });

  it('zooms an image in, out, and resets to fit-to-container', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1],
      offset: 0,
      length: 1,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'photo.png', extension: 'png' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.zoomIn();
    expect(context.states.at(-1)).toMatchObject({ content: { fitToContainer: false, zoom: 1.25 } });

    controller.zoomOut();
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1 } });

    controller.zoomIn();
    controller.resetZoom();
    expect(context.states.at(-1)).toMatchObject({ content: { fitToContainer: true, zoom: 1 } });
  });

  it('publishes an error state when the initial load rejects', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockRejectedValue(new Error('boom'));
    createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('error'));
    expect(context.states.at(-1)).toEqual({ status: 'error', entry: entry(), message: 'boom' });
  });

  it('copies the loaded text window to the clipboard', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [104, 105],
      offset: 0,
      length: 2,
      eof: true,
    });
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.copyContent();

    expect(writeText).toHaveBeenCalledWith('hi');
    vi.unstubAllGlobals();
  });

  it('copies the loaded image to the clipboard as image bytes', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    const write = vi.fn().mockResolvedValue(undefined);
    class FakeClipboardItem {
      constructor(readonly items: Record<string, Blob>) {}
    }
    vi.stubGlobal('navigator', { clipboard: { write } });
    vi.stubGlobal('ClipboardItem', FakeClipboardItem);
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'photo.png', extension: 'png' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    await controller.copyContent();

    expect(write).toHaveBeenCalledTimes(1);
    vi.unstubAllGlobals();
  });

  it('computes text metadata (size/lines/characters/language) when the panel is opened', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [104, 105, 10, 104, 105],
      offset: 0,
      length: 5,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ extension: 'ts', name: 'report.ts', size: 5 }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.toggleMetadataPanel();

    const state = context.states.at(-1);
    expect(state).toMatchObject({
      metadataPanelOpen: true,
      metadata: {
        kind: 'text',
        sizeBytes: 5,
        lineCount: 2,
        characterCount: 5,
        language: 'typescript',
      },
    });
  });

  it('loads every image tag through the backend when the info panel opens', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1],
      offset: 0,
      length: 1,
      eof: true,
    });
    const tags = {
      format: 'JPEG',
      supported: true,
      groups: [{ namespace: 'EXIF', tags: [{ name: 'Make', value: 'ACME' }] }],
    };
    vi.mocked(context.client.readImageMetadata).mockResolvedValue(tags);
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'photo.jpg', extension: 'jpg' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.toggleMetadataPanel();

    await vi.waitFor(() => expect(context.states.at(-1)).toMatchObject({ fullMetadata: tags }));
  });

  it('reports a failed tag read without breaking the viewer', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1],
      offset: 0,
      length: 1,
      eof: true,
    });
    vi.mocked(context.client.readImageMetadata).mockRejectedValue(new Error('boom'));
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'photo.jpg', extension: 'jpg' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.toggleMetadataPanel();

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({ status: 'ready', fullMetadata: 'failed' }),
    );
  });

  it('toggles the metadata panel closed again without discarding the computed metadata', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [104],
      offset: 0,
      length: 1,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.toggleMetadataPanel();
    controller.toggleMetadataPanel();

    const state = context.states.at(-1);
    expect(state).toMatchObject({ metadataPanelOpen: false });
    expect((state as { metadata?: unknown }).metadata).toBeDefined();
  });

  it('fetches git history when the metadata panel is opened', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [104],
      offset: 0,
      length: 1,
      eof: true,
    });
    vi.mocked(context.client.gitFileHistory).mockResolvedValue({
      commits: [
        {
          commitId: 'a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0',
          shortId: 'a1b2c3d',
          authorName: 'Ada Lovelace',
          authorEmail: 'ada@example.com',
          committedAt: '2026-01-15T09:30:00Z',
          summary: 'fix(app): handle empty selection',
          path: 'src/main.ts',
        },
      ],
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.toggleMetadataPanel();
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        gitHistory: [{ summary: 'fix(app): handle empty selection' }],
      }),
    );

    expect(context.client.gitFileHistory).toHaveBeenCalledWith({
      location: entry().location,
    });
  });

  it('resolves git history to an empty list when the file has none, rather than rejecting', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [104],
      offset: 0,
      length: 1,
      eof: true,
    });
    vi.mocked(context.client.gitFileHistory).mockRejectedValue(new Error('network error'));
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.toggleMetadataPanel();
    await vi.waitFor(() => expect(context.states.at(-1)).toMatchObject({ gitHistory: [] }));
  });

  it('loads a PDF and exposes page count/current page, navigable via next/previousPage', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    expect(context.states.at(-1)).toMatchObject({
      content: { kind: 'pdf', pageCount: 3, currentPage: 1, zoom: 1 },
    });

    controller.zoomIn();
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1.25 } });
    controller.setZoom(1.75);
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1.75 } });
    controller.zoomOut();
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1.5 } });
    controller.resetZoom();
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1 } });

    controller.nextPage();
    expect(context.states.at(-1)).toMatchObject({ content: { currentPage: 2 } });
    controller.previousPage();
    controller.previousPage();
    expect(context.states.at(-1)).toMatchObject({ content: { currentPage: 1 } });

    controller.nextPage();
    controller.nextPage();
    controller.nextPage();
    expect(context.states.at(-1)).toMatchObject({ content: { currentPage: 3 } });

    controller.goToPdfPage(2);
    expect(context.states.at(-1)).toMatchObject({ content: { currentPage: 2 } });
  });

  it('opens a PDF on the requested knowledge-evidence page', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      initialPage: 3,
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { kind: 'pdf', pageCount: 3, currentPage: 3 },
      }),
    );
  });

  it('loads the real nested PDF outline and resolves bookmark destinations to pages', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    vi.mocked(loadPdfDocument).mockResolvedValueOnce({
      numPages: 400,
      getOutline: vi.fn().mockResolvedValue([
        {
          title: 'Part one',
          dest: [{ num: 10, gen: 0 }, { name: 'XYZ' }],
          items: [{ title: 'Chapter one', dest: 'chapter-one', items: [] }],
        },
      ]),
      getDestination: vi.fn().mockResolvedValue([{ num: 24, gen: 0 }, { name: 'XYZ' }]),
      getPageIndex: vi.fn(async ({ num }: { num: number }) => num),
    } as never);
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: {
          kind: 'pdf',
          outline: [
            { label: 'Part one', level: 1, page: 11 },
            { label: 'Chapter one', level: 2, page: 25 },
          ],
        },
      }),
    );
  });

  it('uses 25 percentage-point zoom steps around an entered zoom', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1],
      offset: 0,
      length: 1,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'photo.png', extension: 'png' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    controller.setZoom(1.14);
    controller.zoomIn();
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1.25 } });
    controller.setZoom(1.14);
    controller.zoomOut();
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1 } });
  });

  it('finds every PDF occurrence and navigates repeated matches on the same page', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    vi.mocked(loadPdfDocument).mockResolvedValue(
      fakePdfDocument(['apple pie and apple tart', 'banana bread', 'apple crumble']) as never,
    );
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.setPdfSearchQuery('apple');
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        pdfSearch: {
          matches: [
            { pageNumber: 1, occurrenceIndex: 0 },
            { pageNumber: 1, occurrenceIndex: 1 },
            { pageNumber: 3, occurrenceIndex: 0 },
          ],
          currentMatchIndex: 0,
        },
        content: { currentPage: 1 },
      }),
    );

    controller.goToNextPdfMatch();
    expect(context.states.at(-1)).toMatchObject({
      content: { currentPage: 1 },
      pdfSearch: { currentMatchIndex: 1 },
    });

    controller.goToNextPdfMatch();
    expect(context.states.at(-1)).toMatchObject({
      content: { currentPage: 3 },
      pdfSearch: { currentMatchIndex: 2 },
    });

    controller.goToPreviousPdfMatch();
    expect(context.states.at(-1)).toMatchObject({
      content: { currentPage: 1 },
      pdfSearch: { currentMatchIndex: 1 },
    });
  });

  it('publishes a current-page PDF match before scanning the remaining pages', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1],
      offset: 0,
      length: 1,
      eof: true,
    });
    const stalledRead = new Promise<never>(() => undefined);
    const getPage = vi.fn((pageNumber: number) => {
      let read = false;
      return Promise.resolve({
        streamTextContent: () => ({
          getReader: () => ({
            read: () => {
              if (pageNumber !== 2) return stalledRead;
              if (read) return Promise.resolve({ done: true as const, value: undefined });
              read = true;
              return Promise.resolve({
                done: false as const,
                value: { items: [{ str: 'needle on current page' }] },
              });
            },
            releaseLock: () => undefined,
          }),
        }),
      });
    });
    vi.mocked(loadPdfDocument).mockResolvedValue({ numPages: 3, getPage } as never);
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
    controller.goToPdfPage(2);
    controller.setPdfSearchQuery('needle');

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { currentPage: 2 },
        pdfSearch: {
          matches: [{ pageNumber: 2, occurrenceIndex: 0 }],
          currentMatchIndex: 0,
          searching: true,
        },
      }),
    );
    expect(getPage).toHaveBeenCalledWith(2);
    controller.dispose();
  });

  it('searches with a dedicated PDF document when display-page extraction stalls', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    const stalledText = new Promise<{ items: { str: string }[] }>(() => undefined);
    const searchDocument = fakePdfDocument(['TRIZ principles', 'other']);
    vi.mocked(loadPdfDocument)
      .mockResolvedValue(searchDocument as never)
      .mockResolvedValueOnce({
        numPages: 2,
        getPage: () => Promise.resolve({ getTextContent: () => stalledText }),
      } as never);
    const loadCountBefore = vi.mocked(loadPdfDocument).mock.calls.length;
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.setPdfSearchQuery('triz');

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { searchDocument },
        pdfSearch: {
          matches: [{ pageNumber: 1, occurrenceIndex: 0 }],
          currentMatchIndex: 0,
          searching: false,
        },
      }),
    );
    expect(loadPdfDocument).toHaveBeenCalledTimes(loadCountBefore + 2);
    controller.dispose();
  });

  it('searches PDF text without requiring ReadableStream async iteration', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    const chunks = [
      { items: [{ str: 'TRIZ principles' }], styles: {}, lang: null },
      { items: [{ str: 'continued' }], styles: {}, lang: null },
    ];
    const streamWithoutAsyncIterator = {
      getReader: () => ({
        read: vi
          .fn()
          .mockResolvedValueOnce({ done: false, value: chunks[0] })
          .mockResolvedValueOnce({ done: false, value: chunks[1] })
          .mockResolvedValueOnce({ done: true, value: undefined }),
        releaseLock: vi.fn(),
      }),
    };
    vi.mocked(loadPdfDocument)
      .mockResolvedValue({
        numPages: 1,
        getPage: () =>
          Promise.resolve({
            getTextContent: () =>
              Promise.reject(
                new TypeError("undefined is not a function (near '...value of readableStream...')"),
              ),
            streamTextContent: () => streamWithoutAsyncIterator,
          }),
      } as never)
      .mockResolvedValueOnce(fakePdfDocument(['display page']) as never);
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.setPdfSearchQuery('triz');

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        pdfSearch: {
          matches: [{ pageNumber: 1, occurrenceIndex: 0 }],
          currentMatchIndex: 0,
          searching: false,
          error: undefined,
        },
      }),
    );
    controller.dispose();
  });

  it('ends PDF search when text extraction fails', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    vi.mocked(loadPdfDocument)
      .mockResolvedValue({
        numPages: 1,
        getPage: () => Promise.reject(new Error('text extraction failed')),
      } as never)
      .mockResolvedValueOnce(fakePdfDocument(['display page']) as never);
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.setPdfSearchQuery('triz');

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        pdfSearch: {
          matches: [],
          currentMatchIndex: undefined,
          searching: false,
          error: 'text extraction failed',
        },
      }),
    );
    controller.dispose();
  });

  it('clears PDF search matches when the query is emptied', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    vi.mocked(loadPdfDocument).mockResolvedValue(fakePdfDocument(['apple', 'banana']) as never);
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.setPdfSearchQuery('apple');
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        pdfSearch: { matches: [{ pageNumber: 1, occurrenceIndex: 0 }] },
      }),
    );

    controller.setPdfSearchQuery('');
    expect(context.states.at(-1)).toMatchObject({ pdfSearch: { query: '', matches: [] } });
  });

  it('applies case-sensitive, whole-word, and regex options to PDF search', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1],
      offset: 0,
      length: 1,
      eof: true,
    });
    vi.mocked(loadPdfDocument).mockResolvedValue(
      fakePdfDocument(['Apple pie', 'apple tart', 'PineApple']) as never,
    );
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'report.pdf', extension: 'pdf' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));

    controller.setSearchOptions({ query: 'Apple', caseSensitive: true, wholeWord: true });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        pdfSearch: { matches: [{ pageNumber: 1, occurrenceIndex: 0 }] },
      }),
    );

    controller.setSearchOptions({ query: '^apple', regex: true, caseSensitive: false });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        pdfSearch: {
          matches: [
            { pageNumber: 1, occurrenceIndex: 0 },
            { pageNumber: 2, occurrenceIndex: 0 },
          ],
        },
      }),
    );
  });

  it('loads an EPUB, parsing container.xml/OPF and rendering the first chapter', async () => {
    const context = setup();
    const containerXml =
      '<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>';
    const opfXml =
      '<package><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Book</dc:title></metadata>' +
      '<manifest>' +
      '<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>' +
      '<item id="c2" href="c2.xhtml" media-type="application/xhtml+xml"/>' +
      '<item id="c3" href="c3.xhtml" media-type="application/xhtml+xml"/>' +
      '<item id="cover" href="images/cover.png" media-type="image/png"/>' +
      '</manifest>' +
      '<spine><itemref idref="c1"/><itemref idref="c2"/><itemref idref="c3"/></spine>' +
      '</package>';
    const chapterHtml: Record<string, string> = {
      'archive:///tmp/report.txt!/OEBPS/c1.xhtml':
        '<p>Chapter one repeats chapter</p><img src="images/cover.png" alt="Cover">',
      'archive:///tmp/report.txt!/OEBPS/c2.xhtml': '<p>Chapter two</p>',
      'archive:///tmp/report.txt!/OEBPS/c3.xhtml': '<p>Chapter three</p>',
    };
    vi.mocked(context.client.readFileRange).mockImplementation(async (request) => {
      const uri = request.location.uri;
      if (uri.endsWith('OEBPS/images/cover.png')) {
        return { data: [137, 80, 78, 71], offset: 0, length: 4, eof: true };
      }
      const text = uri.endsWith('META-INF/container.xml')
        ? containerXml
        : uri.endsWith('OEBPS/content.opf')
          ? opfXml
          : (chapterHtml[uri] ?? '');
      const data = Array.from(new TextEncoder().encode(text));
      return { data, offset: 0, length: data.length, eof: true };
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'book.epub', extension: 'epub' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { kind: 'epub', currentChapterHtml: expect.any(String) },
      }),
    );
    expect(context.states.at(-1)).toMatchObject({
      content: {
        title: 'Book',
        chapterCount: 3,
        currentChapter: 0,
        loadingChapter: false,
        sectionLabels: [undefined, undefined, undefined],
      },
    });
    expect(
      (context.states.at(-1) as { content: { currentChapterHtml: string } }).content
        .currentChapterHtml,
    ).toContain('Chapter one');
    expect(
      (context.states.at(-1) as { content: { currentChapterHtml: string } }).content
        .currentChapterHtml,
    ).toContain('src="data:image/png;base64,iVBORw=="');
    expect(context.client.readFileRange).toHaveBeenCalledWith(
      {
        location: {
          providerId: 'archive',
          uri: 'archive:///tmp/report.txt!/OEBPS/images/cover.png',
        },
        offset: 0,
        length: 1024 * 1024,
      },
      expect.any(AbortSignal),
    );

    controller.nextPage();
    await vi.waitFor(() =>
      expect(
        (context.states.at(-1) as { content: { currentChapterHtml?: string } }).content
          .currentChapterHtml,
      ).toContain('Chapter two'),
    );
    expect(context.states.at(-1)).toMatchObject({ content: { currentChapter: 1 } });

    controller.goToEpubSection(2);
    await vi.waitFor(() =>
      expect(
        (context.states.at(-1) as { content: { currentChapterHtml?: string } }).content
          .currentChapterHtml,
      ).toContain('Chapter three'),
    );
    expect(context.states.at(-1)).toMatchObject({ content: { currentChapter: 2 } });

    controller.setEpubSearchQuery('chapter');
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { currentChapter: 0 },
        epubSearch: {
          matches: [
            { chapterNumber: 1, occurrenceIndex: 0 },
            { chapterNumber: 1, occurrenceIndex: 1 },
            { chapterNumber: 2, occurrenceIndex: 0 },
            { chapterNumber: 3, occurrenceIndex: 0 },
          ],
          currentMatchIndex: 0,
          searching: false,
        },
      }),
    );

    controller.goToNextEpubMatch();
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { currentChapter: 0 },
        epubSearch: { currentMatchIndex: 1 },
      }),
    );

    controller.goToNextEpubMatch();
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { currentChapter: 1, currentChapterHtml: expect.stringContaining('Chapter two') },
        epubSearch: { currentMatchIndex: 2 },
      }),
    );

    controller.goToEpubSection(0, 'ch1.4');
    expect(context.states.at(-1)).toMatchObject({
      content: { currentChapter: 0, targetFragment: 'ch1.4' },
    });

    controller.zoomIn();
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1.25 } });
    controller.zoomOut();
    expect(context.states.at(-1)).toMatchObject({ content: { zoom: 1 } });

    controller.followEpubLink('c2.xhtml#details');
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: {
          currentChapter: 1,
          currentChapterHtml: expect.stringContaining('Chapter two'),
          targetFragment: 'details',
        },
      }),
    );
  });

  it('repairs a malformed EPUB spine when numbered TOC labels confirm the order', async () => {
    const context = setup();
    const containerXml =
      '<container><rootfiles><rootfile full-path="content.opf"/></rootfiles></container>';
    const opfXml =
      '<package><manifest>' +
      '<item id="c11" href="chapter_11.xhtml" media-type="application/xhtml+xml"/>' +
      '<item id="c10" href="chapter_10.xhtml" media-type="application/xhtml+xml"/>' +
      '<item id="c12" href="chapter_12.xhtml" media-type="application/xhtml+xml"/>' +
      '<item id="c5" href="chapter_05.xhtml" media-type="application/xhtml+xml"/>' +
      '<item id="toc" href="toc.ncx" media-type="application/x-dtbncx+xml"/>' +
      '</manifest><spine toc="toc">' +
      '<itemref idref="c11"/><itemref idref="c10"/><itemref idref="c12"/><itemref idref="c5"/>' +
      '</spine></package>';
    const tocXml = `<ncx><navMap>
      <navPoint><navLabel><text>Chapter Eleven</text></navLabel><content src="chapter_11.xhtml"/></navPoint>
      <navPoint><navLabel><text>Chapter Ten</text></navLabel><content src="chapter_10.xhtml"/></navPoint>
      <navPoint><navLabel><text>Chapter Twelve</text></navLabel><content src="chapter_12.xhtml"/></navPoint>
      <navPoint><navLabel><text>Chapter Five</text></navLabel><content src="chapter_05.xhtml"/></navPoint>
    </navMap></ncx>`;
    vi.mocked(context.client.readFileRange).mockImplementation(async (request) => {
      const uri = request.location.uri;
      const text = uri.endsWith('META-INF/container.xml')
        ? containerXml
        : uri.endsWith('content.opf')
          ? opfXml
          : uri.endsWith('toc.ncx')
            ? tocXml
            : uri.endsWith('chapter_05.xhtml')
              ? '<h1>Chapter Five</h1>'
              : '';
      const data = Array.from(new TextEncoder().encode(text));
      return { data, offset: 0, length: data.length, eof: true };
    });

    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'book.epub', extension: 'epub' }),
      update: (state) => context.states.push(state),
    });

    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: {
          kind: 'epub',
          chapterCount: 4,
          currentChapter: 0,
          currentChapterHtml: expect.stringContaining('Chapter Five'),
          sectionLabels: ['Chapter Five', 'Chapter Ten', 'Chapter Eleven', 'Chapter Twelve'],
        },
      }),
    );
  });

  it('shows an error for an EPUB without a locatable OPF package document', async () => {
    const context = setup();
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: Array.from(new TextEncoder().encode('<container><rootfiles/></container>')),
      offset: 0,
      length: 10,
      eof: true,
    });
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'book.epub', extension: 'epub' }),
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('error'));
  });

  it('loads a comic archive, fetching the first page and paginating on demand', async () => {
    const context = setup();
    const paneId = 'pane-a' as PaneId;
    vi.mocked(context.client.listDirectory).mockResolvedValue({
      paneId,
      requestId: 'req-1',
      revision: 1,
      location: { providerId: 'archive', uri: 'archive:///tmp/book.cbz!/' },
      writable: false,
      hasMore: false,
      loadingState: { type: 'loaded' },
      entries: [
        entry({
          id: 'page-2',
          name: 'page02.jpg',
          extension: 'jpg',
          location: { providerId: 'archive', uri: 'archive:///tmp/book.cbz!/page02.jpg' },
        }),
        entry({
          id: 'page-1',
          name: 'page01.jpg',
          extension: 'jpg',
          location: { providerId: 'archive', uri: 'archive:///tmp/book.cbz!/page01.jpg' },
        }),
      ],
    });
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'book.cbz', extension: 'cbz' }),
      workspaceId: 'workspace-1',
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { kind: 'comic', currentPageDataUri: expect.any(String) },
      }),
    );
    expect(context.states.at(-1)).toMatchObject({
      content: { pageCount: 2, currentPage: 0, loadingPage: false },
    });

    controller.nextPage();
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { currentPage: 1, loadingPage: false },
      }),
    );
  });

  it('finds comic pages nested inside a single wrapper folder at the archive root', async () => {
    // Some CBR/CBZ archives (e.g. "one folder per volume" scans) wrap their pages in a top-level
    // directory instead of placing them at the archive root - the root listing alone finds no
    // images, so the controller must descend into subdirectories before giving up.
    const context = setup();
    vi.mocked(context.client.listDirectory).mockImplementation(async (request) => {
      const atRoot = request.location.uri === 'archive:///tmp/book.cbr!/';
      return {
        paneId: 'pane-a' as PaneId,
        requestId: 'req-1',
        revision: 1,
        location: request.location,
        writable: false,
        hasMore: false,
        loadingState: { type: 'loaded' },
        entries: atRoot
          ? [
              entry({
                id: 'wrapper',
                name: 'Volume 1',
                kind: 'directory',
                location: { providerId: 'archive', uri: 'archive:///tmp/book.cbr!/Volume 1' },
              }),
            ]
          : [
              entry({
                id: 'page-1',
                name: 'page01.jpg',
                extension: 'jpg',
                location: {
                  providerId: 'archive',
                  uri: 'archive:///tmp/book.cbr!/Volume 1/page01.jpg',
                },
              }),
            ],
      };
    });
    vi.mocked(context.client.readFileRange).mockResolvedValue({
      data: [1, 2, 3],
      offset: 0,
      length: 3,
      eof: true,
    });
    createFileViewerController({
      client: context.client,
      entry: entry({ name: 'book.cbr', extension: 'cbr' }),
      workspaceId: 'workspace-1',
      update: (state) => context.states.push(state),
    });
    await vi.waitFor(() =>
      expect(context.states.at(-1)).toMatchObject({
        content: { kind: 'comic', pageCount: 1, currentPageDataUri: expect.any(String) },
      }),
    );
  });

  it('shows an error for a comic opened without workspace context', async () => {
    const context = setup();
    const controller = createFileViewerController({
      client: context.client,
      entry: entry({ name: 'book.cbz', extension: 'cbz' }),
      update: (state) => context.states.push(state),
    });
    void controller;
    await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('error'));
  });

  it('stops publishing after dispose', async () => {
    const context = setup();
    const pending = new Promise<never>(() => undefined);
    vi.mocked(context.client.readFileRange).mockReturnValue(pending);
    const controller = createFileViewerController({
      client: context.client,
      entry: entry(),
      update: (state) => context.states.push(state),
    });
    const countBeforeDispose = context.states.length;
    controller.dispose();

    await controller.loadMore();

    expect(context.states.length).toBe(countBeforeDispose);
  });

  describe('geographic files (task 0277)', () => {
    const document = {
      format: 'geojson',
      collection: { type: 'FeatureCollection' as const, features: [] },
      totalFeatures: 0,
      displayedFeatures: 0,
      truncated: false,
      warnings: [],
      skipped: [],
    };

    it('opens a .geojson file on the map and lets the user select a feature', async () => {
      const context = setup();
      vi.mocked(context.client.readGeoFile).mockResolvedValue(document);
      const controller = createFileViewerController({
        client: context.client,
        entry: entry({ name: 'places.geojson', extension: 'geojson' }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.states.at(-1)?.status).toBe('ready'));
      expect(context.states.at(-1)).toMatchObject({
        geoView: 'map',
        content: { kind: 'geo', selectedIndex: undefined },
      });
      controller.selectGeoFeature(2);
      expect(context.states.at(-1)).toMatchObject({ content: { kind: 'geo', selectedIndex: 2 } });
    });

    it('re-reads another GeoPackage layer without leaving the map', async () => {
      const context = setup();
      vi.mocked(context.client.readGeoFile).mockResolvedValue({ ...document, format: 'gpkg' });
      const controller = createFileViewerController({
        client: context.client,
        entry: entry({ name: 'two.gpkg', extension: 'gpkg' }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.states.at(-1)).toMatchObject({ geoView: 'map' }));
      const before = context.states.length;
      controller.setGeoLayer('towers');
      await vi.waitFor(() => expect(context.states.length).toBeGreaterThan(before));
      expect(context.client.readGeoFile).toHaveBeenLastCalledWith(
        expect.anything(),
        expect.anything(),
        { layer: 'towers' },
      );
      expect(context.states.slice(before).every((state) => state.status === 'ready')).toBe(true);
    });

    it('reads other bounds of a large file and keeps the selected feature', async () => {
      const context = setup();
      const feature = (id: number) => ({
        type: 'Feature' as const,
        id,
        geometry: null,
        properties: {},
      });
      const large = { ...document, format: 'fgb', viewportQuery: true };
      vi.mocked(context.client.readGeoFile)
        .mockResolvedValueOnce({
          ...large,
          collection: { type: 'FeatureCollection', features: [feature(1), feature(2)] },
        })
        .mockResolvedValue({
          ...large,
          collection: { type: 'FeatureCollection', features: [feature(2), feature(3)] },
        });
      const controller = createFileViewerController({
        client: context.client,
        entry: entry({ name: 'big.fgb', extension: 'fgb' }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.states.at(-1)).toMatchObject({ geoView: 'map' }));
      controller.selectGeoFeature(1);
      controller.setGeoBounds([4, 51, 6, 53]);
      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({ content: { selectedIndex: 0 } }),
      );
      expect(context.client.readGeoFile).toHaveBeenLastCalledWith(
        expect.anything(),
        expect.anything(),
        { bounds: [4, 51, 6, 53] },
      );
    });

    it('switches to the raw text view and back', async () => {
      const context = setup();
      vi.mocked(context.client.readGeoFile).mockResolvedValue(document);
      vi.mocked(context.client.readFileRange).mockResolvedValue({
        data: Array.from(new TextEncoder().encode('{"type":"FeatureCollection"}')),
        offset: 0,
        length: 28,
        eof: true,
      });
      const controller = createFileViewerController({
        client: context.client,
        entry: entry({ name: 'places.geojson', extension: 'geojson' }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.states.at(-1)).toMatchObject({ geoView: 'map' }));
      controller.toggleGeoRaw();
      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({ geoView: 'raw', content: { kind: 'text' } }),
      );
      controller.toggleGeoRaw();
      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({ geoView: 'map', content: { kind: 'geo' } }),
      );
    });

    it('opens a CSV with detected coordinates on the map and re-reads it with chosen options', async () => {
      const context = setup();
      vi.mocked(context.client.readGeoFile).mockResolvedValue({
        ...document,
        format: 'csv',
        csv: {
          headers: ['name', 'X', 'Y'],
          delimiter: ',',
          xColumn: 'X',
          yColumn: 'Y',
          crs: 'EPSG:28992',
          crsGuessed: true,
          columnsDetected: true,
          rows: 2,
          skippedRows: 0,
        },
      });
      const controller = createFileViewerController({
        client: context.client,
        entry: entry({ name: 'places.csv', extension: 'csv', size: 100 }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.states.at(-1)).toMatchObject({ geoView: 'map' }));
      expect(context.client.readGeoFile).toHaveBeenLastCalledWith(
        expect.anything(),
        expect.anything(),
        undefined,
      );

      controller.setCsvOptions({ crs: 'EPSG:25832', xColumn: 'Y', yColumn: 'X' });
      await vi.waitFor(() =>
        expect(context.client.readGeoFile).toHaveBeenLastCalledWith(
          expect.anything(),
          expect.anything(),
          { csv: { crs: 'EPSG:25832', xColumn: 'Y', yColumn: 'X' } },
        ),
      );
    });

    it('keeps a CSV without coordinates as a table, and shows the map error when asked for', async () => {
      const context = setup();
      vi.mocked(context.client.readGeoFile).mockResolvedValue({
        ...document,
        format: 'csv',
        error: { message: 'no latitude/longitude, x/y or WKT geometry column was found' },
        csv: {
          headers: ['name', 'age'],
          delimiter: ',',
          crsGuessed: false,
          columnsDetected: false,
          rows: 0,
          skippedRows: 0,
        },
      });
      const controller = createFileViewerController({
        client: context.client,
        entry: entry({ name: 'people.csv', extension: 'csv', size: 100 }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.client.readGeoFile).toHaveBeenCalled());
      await vi.waitFor(() => expect(context.states.at(-1)?.status).not.toBe('loading'));
      expect(
        context.states.some((state) => state.status === 'ready' && state.content.kind === 'geo'),
      ).toBe(false);

      controller.openCsvOnMap();
      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({
          geoView: 'map',
          content: { kind: 'geo', document: { csv: { headers: ['name', 'age'] } } },
        }),
      );
    });

    it('does not try a large CSV on the map unless asked', async () => {
      const context = setup();
      createFileViewerController({
        client: context.client,
        entry: entry({ name: 'big.csv', extension: 'csv', size: 50 * 1024 * 1024 }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.states.at(-1)?.status).not.toBe('loading'));
      expect(context.client.readGeoFile).not.toHaveBeenCalled();
    });

    it('opens an ordinary .json file as data, without asking the backend to parse it', async () => {
      const context = setup();
      vi.mocked(context.client.readFileRange).mockResolvedValue({
        data: Array.from(new TextEncoder().encode('{"name":"x"}')),
        offset: 0,
        length: 12,
        eof: true,
      });
      createFileViewerController({
        client: context.client,
        entry: entry({ name: 'data.json', extension: 'json' }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() => expect(context.states.at(-1)?.status).not.toBe('loading'));
      expect(context.client.readGeoFile).not.toHaveBeenCalled();
    });

    it('sends a .json file that starts like GeoJSON to the map', async () => {
      const context = setup();
      vi.mocked(context.client.readGeoFile).mockResolvedValue(document);
      vi.mocked(context.client.readFileRange).mockResolvedValue({
        data: Array.from(new TextEncoder().encode('{"type":"FeatureCollection","features":[]}')),
        offset: 0,
        length: 40,
        eof: true,
      });
      createFileViewerController({
        client: context.client,
        entry: entry({ name: 'data.json', extension: 'json' }),
        update: (state) => context.states.push(state),
      });
      await vi.waitFor(() =>
        expect(context.states.at(-1)).toMatchObject({ content: { kind: 'geo' } }),
      );
    });
  });
});
