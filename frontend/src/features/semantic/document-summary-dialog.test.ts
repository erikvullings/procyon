import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { isTicked } from '../../components/tick-box.test-support';
import { setLocale } from '../../i18n';
import type { EntrySummary } from '../../models';
import { DocumentSummaryDialog } from './document-summary-dialog';

let root: HTMLElement;

const entry: EntrySummary = {
  id: '11111111-1111-4111-8111-111111111111',
  location: { providerId: 'local', uri: 'file:///documents/report.txt' },
  name: 'report.txt',
  kind: 'file',
  size: 128,
  hidden: false,
  readOnly: false,
  extension: 'txt',
  mimeType: 'text/plain',
  metadataRevision: 1,
};

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('DocumentSummaryDialog', () => {
  it('shows a preparation skeleton, then no selected text, without requiring a generation profile', async () => {
    const client = new MockFileManagerClient();
    const original = client.previewDocumentSummary.bind(client);
    let finish: (() => void) | undefined;
    const preview = vi
      .spyOn(client, 'previewDocumentSummary')
      .mockImplementation(async (request, signal) => {
        await new Promise<void>((resolve) => {
          finish = resolve;
        });
        return original(request, signal);
      });
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry,
          onClose: vi.fn(),
        }),
    });

    await vi.waitFor(() => expect(preview).toHaveBeenCalledOnce());
    m.redraw.sync();
    expect(root.textContent).toContain('Preparing document content');
    expect(root.textContent).not.toContain('Key passages');
    expect(
      root.querySelector('.fm-document-summary-progress[aria-busy="true"] .mm-skeleton'),
    ).not.toBeNull();
    expect(root.querySelector('.fm-document-summary-text')).toBeNull();
    finish?.();
    await vi.waitFor(() => expect(root.textContent).not.toContain('Preparing document content'));
    expect(root.textContent).toContain('Configure a generation profile');
    expect(root.querySelector('.fm-document-summary-text')).toBeNull();
    expect(root.textContent).not.toContain('A representative passage');
    expect(root.textContent).not.toContain('Key passages');
  });

  it('discloses cloud transfer and generates a persisted summary', async () => {
    const client = new MockFileManagerClient();
    const preview = vi.spyOn(client, 'previewDocumentSummary');
    await client.createLlmProfile({
      name: 'Cloud profile',
      preset: 'openAiCompatible',
      baseUrl: 'https://llm.example.test',
      deployment: null,
      apiVersion: null,
      model: 'summary-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: true,
    });
    const originalGenerate = client.generateDocumentSummary.bind(client);
    vi.spyOn(client, 'generateDocumentSummary').mockImplementation(async (request, signal) => ({
      ...(await originalGenerate(request, signal)),
      title: {
        value: 'Evidence review',
        source: 'aiExtracted',
        supportingChunkId: 'mock-chunk',
        provenance: '{"kind":"exact","value":{"kind":"pdfBlock","page_number":2,"block_index":1}}',
        quote: 'Document title: Evidence review',
      },
      authors: [],
    }));
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry,
          onClose: vi.fn(),
        }),
    });

    await vi.waitFor(() => expect(root.textContent).toContain('selected cloud provider'));
    expect(root.textContent).not.toContain('estimated tokens');
    expect(root.textContent).not.toContain('context window');
    expect(root.querySelector('.fm-document-summary-profile')).toBeNull();
    expect(root.querySelector('.fm-document-summary-image-mode')).toBeNull();
    expect(preview).toHaveBeenLastCalledWith(expect.objectContaining({ inputTokenBudget: 6_144 }));
    await vi.waitFor(() => expect(root.textContent).toContain('A concise document summary.'));
    expect(root.textContent).toContain('Evidence review · AI-extracted · page 2');
    expect(root.querySelector('details.fm-document-summary-source blockquote')?.textContent).toBe(
      'Document title: Evidence review',
    );
    expect(root.textContent).toContain('AuthorsUnavailable');
    expect(root.textContent).toContain('Full summary');

    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const copyButtons = [...root.querySelectorAll<HTMLButtonElement>('.fm-document-summary-copy')];
    // Copy all (icon above the result), then brief and full.
    expect(copyButtons).toHaveLength(3);
    copyButtons[1]?.click();
    await vi.waitFor(() => expect(writeText).toHaveBeenCalledWith('A concise document summary.'));
    const copyAll = [...root.querySelectorAll<HTMLButtonElement>('button')].find((button) =>
      button.textContent?.includes('Copy summary'),
    );
    copyAll?.click();
    await vi.waitFor(() =>
      expect(writeText).toHaveBeenLastCalledWith(expect.stringContaining('Evidence review')),
    );
  });

  it('shows an accessible skeleton during summary generation and keeps text inspectable', async () => {
    const client = new MockFileManagerClient();
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'summary-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    const original = client.generateDocumentSummary.bind(client);
    let finish: (() => void) | undefined;
    vi.spyOn(client, 'generateDocumentSummary').mockImplementation(async (request, signal) => {
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
      return original(request, signal);
    });
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry,
          onClose: vi.fn(),
        }),
    });
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-document-summary-progress')).not.toBeNull(),
    );
    m.redraw.sync();
    const progress = root.querySelector('.fm-document-summary-progress');
    expect(progress?.getAttribute('role')).toBe('status');
    expect(progress?.getAttribute('aria-busy')).toBe('true');
    expect(progress?.textContent).toContain(
      'Generating summary using Local profile · summary-model',
    );
    expect(progress?.querySelectorAll('.fm-document-summary-skeleton .mm-skeleton')).toHaveLength(
      4,
    );
    expect(progress?.querySelector('.mm-skeleton-group')?.getAttribute('aria-hidden')).toBe('true');
    expect(root.querySelector('.fm-document-summary-text')).toBeNull();
    finish?.();
    await vi.waitFor(() => expect(root.querySelector('.fm-document-summary-progress')).toBeNull());
    expect(root.textContent).toContain('A concise document summary.');
  });

  it('uses the whole source with a visible multi-pass warning instead of a representative-only switch', async () => {
    const client = new MockFileManagerClient();
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'summary-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    const preview = vi.spyOn(client, 'previewDocumentSummary');
    const originalGenerate = client.generateDocumentSummary.bind(client);
    let finish: (() => void) | undefined;
    vi.spyOn(client, 'generateDocumentSummary').mockImplementation(async (request, signal) => {
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
      return originalGenerate(request, signal);
    });
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry: {
            ...entry,
            location: { providerId: 'local', uri: 'file:///documents/large-report.txt' },
          },
          onClose: vi.fn(),
        }),
    });

    await vi.waitFor(() => expect(root.textContent).toContain('Summarizing in parts'));
    expect(root.textContent).not.toContain('token');
    expect(root.textContent).not.toContain('Showing the beginning only');
    expect(root.querySelector('.fm-document-summary-input-mode')).toBeNull();
    expect(preview).toHaveBeenLastCalledWith(expect.objectContaining({ inputTokenBudget: 6_144 }));
    finish?.();
  });

  it('offers images only for a vision-capable document and keeps them off by default', async () => {
    const client = new MockFileManagerClient();
    await client.createLlmProfile({
      name: 'Vision profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'vision-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    const preview = vi.spyOn(client, 'previewDocumentSummary');
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry: {
            ...entry,
            name: 'report.docx',
            extension: 'docx',
            location: { providerId: 'local', uri: 'file:///documents/report.docx' },
          },
          onClose: vi.fn(),
        }),
    });

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-document-summary-image-mode')).not.toBeNull(),
    );
    const includeImages = root.querySelector<HTMLElement>(
      '.fm-document-summary-image-mode [role="checkbox"]',
    );
    expect(isTicked(includeImages)).toBe(false);
    includeImages?.click();

    await vi.waitFor(() => expect(root.textContent).toContain('1 embedded image'));
    expect(preview).toHaveBeenLastCalledWith(expect.objectContaining({ includeImages: true }));
  });

  it('generates at once when no persisted summary exists, without showing extracted text', async () => {
    const client = new MockFileManagerClient();
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'summary-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    vi.spyOn(client, 'getDocumentSummary').mockResolvedValue(null);

    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry,
          onClose: vi.fn(),
        }),
    });

    await vi.waitFor(() => expect(root.textContent).toContain('A concise document summary.'));
    expect(root.textContent).not.toContain('A representative passage');
    expect(root.textContent).not.toContain('The summary could not be loaded.');
  });

  it('reports preview extraction failure instead of showing empty text', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'previewDocumentSummary').mockRejectedValue(
      new Error('Document exceeds the extraction limit'),
    );
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry,
          onClose: vi.fn(),
        }),
    });
    await vi.waitFor(() =>
      expect(root.textContent).toContain('Document exceeds the extraction limit'),
    );
    expect(root.querySelector('.fm-document-summary-text')).toBeNull();
    expect(root.querySelector('.fm-document-summary-progress')).toBeNull();
  });

  it.each(['missing source estimate', 'zero context window'])(
    'refuses generation on %s instead of displaying invalid preflight numbers',
    async (invalid) => {
      const client = new MockFileManagerClient();
      await client.createLlmProfile({
        name: 'Local profile',
        preset: 'ollama',
        baseUrl: 'http://127.0.0.1:11434',
        deployment: null,
        apiVersion: null,
        model: 'summary-model',
        credential: null,
        advanced: {
          contextWindow: 8_192,
          maximumAnswerTokens: 1_024,
          temperature: 0.2,
          timeoutSeconds: 30,
          tlsPolicy: 'requireValidCertificate',
          customHeaders: {},
        },
        capabilities: ['chatCompletions'],
        redactFilenames: false,
      });
      const original = client.previewDocumentSummary.bind(client);
      vi.spyOn(client, 'previewDocumentSummary').mockImplementation(async (request, signal) => {
        const preview = await original(request, signal);
        if (invalid === 'missing source estimate') {
          Reflect.deleteProperty(preview, 'sourceTokens');
        } else {
          preview.effectiveContextWindow = 0;
        }
        return preview;
      });
      m.mount(root, {
        view: () =>
          m(DocumentSummaryDialog, {
            open: true,
            client,
            workspaceId: '22222222-2222-4222-8222-222222222222',
            entry,
            onClose: vi.fn(),
          }),
      });

      await vi.waitFor(() => expect(root.textContent).toContain('Summary data is incomplete'));
      expect(root.textContent).not.toContain('undefined');
      expect(root.textContent).not.toContain('0-token');
      expect(
        [...root.querySelectorAll<HTMLButtonElement>('button')].find((button) =>
          button.textContent?.includes('Generate summary'),
        ),
      ).toBeUndefined();
    },
  );

  it('surfaces generation endpoint errors instead of hiding them', async () => {
    const client = new MockFileManagerClient();
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'summary-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    vi.spyOn(client, 'generateDocumentSummary').mockRejectedValue({
      code: 'providerUnavailable',
      message: 'Ollama is not reachable at http://127.0.0.1:11434',
    });
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry,
          onClose: vi.fn(),
        }),
    });

    expect(root.querySelector('.fm-document-summary-image-mode')).toBeNull();

    await vi.waitFor(() =>
      expect(root.textContent).toContain('Ollama is not reachable at http://127.0.0.1:11434'),
    );
  });

  it('describes code without a title or author section', async () => {
    const client = new MockFileManagerClient();
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'summary-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry: {
            ...entry,
            name: 'main.rs',
            extension: 'rs',
            location: { providerId: 'local', uri: 'file:///src/main.rs' },
          },
          onClose: vi.fn(),
        }),
    });

    await vi.waitFor(() => expect(root.textContent).toContain('A concise document summary.'));
    expect(root.textContent).toContain('Description · main.rs');
    expect(root.querySelector('.fm-document-summary-result h4')?.textContent).toBe('Brief');
    expect(root.textContent).not.toContain('Authors');
  });

  it('adds the generated text to the top of a plain text file at once', async () => {
    const client = new MockFileManagerClient();
    await client.createLlmProfile({
      name: 'Local profile',
      preset: 'ollama',
      baseUrl: 'http://127.0.0.1:11434',
      deployment: null,
      apiVersion: null,
      model: 'summary-model',
      credential: null,
      advanced: {
        contextWindow: 8_192,
        maximumAnswerTokens: 1_024,
        temperature: 0.2,
        timeoutSeconds: 30,
        tlsPolicy: 'requireValidCertificate',
        customHeaders: {},
      },
      capabilities: ['chatCompletions'],
      redactFilenames: false,
    });
    const load = vi.spyOn(client, 'loadEditableFile').mockResolvedValue({
      content: 'hello',
      revision: 'rev-1',
      size: 5,
      encoding: 'utf-8',
      lineEnding: 'lf',
      byteOrderMark: false,
    });
    const save = vi
      .spyOn(client, 'saveEditableFile')
      .mockResolvedValue({ overwroteConflict: false, revision: 'rev-2', size: 9 });
    const onWritten = vi.fn();
    m.mount(root, {
      view: () =>
        m(DocumentSummaryDialog, {
          open: true,
          client,
          workspaceId: '22222222-2222-4222-8222-222222222222',
          entry,
          onWritten,
          onClose: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('A concise document summary.'));
    // Current summary from the same profile: regenerating would only repeat it.
    expect(
      [...root.querySelectorAll('button')].some((button) =>
        button.textContent?.includes('Regenerate'),
      ),
    ).toBe(false);

    root.querySelector<HTMLButtonElement>('.fm-document-summary-write-start')?.click();

    await vi.waitFor(() => expect(save).toHaveBeenCalledOnce());
    expect(onWritten).toHaveBeenCalledWith(entry.location);
    expect(load).toHaveBeenCalledWith({ location: entry.location });
    const request = save.mock.calls[0]?.[0];
    expect(request?.expectedRevision).toBe('rev-1');
    expect(request?.content).toMatch(/^Brief\nA concise document summary\./);
    expect(request?.content.endsWith('\n\nhello')).toBe(true);
    await vi.waitFor(() =>
      expect(root.querySelector('[role="status"]')?.textContent).toContain('Added as a comment'),
    );
    // Written once: the button stays disabled so the same text is not added again.
    expect(
      root.querySelector<HTMLButtonElement>('.fm-document-summary-write-start')?.disabled,
    ).toBe(true);
  });
});
