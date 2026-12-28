import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../../api/client/mock-file-manager-client';
import type { EntrySummary } from '../../../models';
import { resolvePreviewKind } from '../content-preview';
import { createFileViewerController } from '../file-viewer-controller';
import { mockEntry, mountPreview } from './test-host';

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.append(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

const shown = (text: string) =>
  vi.waitFor(() => {
    m.redraw.sync();
    expect(root.textContent).toContain(text);
  });

describe('executable preview', () => {
  it.each(['a.exe', 'a.DLL', 'a.so', 'a.dylib', 'a.apk'])('claims %s', (name) => {
    expect(resolvePreviewKind(mockEntry(name))).toBe('executable');
  });

  it('claims an .app folder, but no other folder', () => {
    const folder = (name: string): EntrySummary => ({ ...mockEntry(name), kind: 'directory' });
    expect(resolvePreviewKind(folder('Widget.app'))).toBe('executable');
    expect(resolvePreviewKind(folder('tool.exe'))).toBe('metadata');
  });

  it('shows the architecture and facts', async () => {
    const { controller } = mountPreview(root, new MockFileManagerClient(), 'Work-program.exe');
    await shown('PE32+');
    expect(root.textContent).toContain('x86-64');
    expect(root.textContent).toContain('Procyon Test');
    controller.dispose();
  });

  it.each([
    ['tool', [0x7f, 0x45, 0x4c, 0x46], 'document'],
    ['libm.so.6', [0x7f, 0x45, 0x4c, 0x46], 'document'],
    ['LICENSE', [0x4d, 0x49, 0x54, 0x20], 'text'],
  ])('tells %s by its first bytes', async (name, head, expected) => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'readFileRange').mockResolvedValue({ data: head, eof: true } as never);
    let content: string | undefined;
    const controller = createFileViewerController({
      client,
      entry: mockEntry(name),
      update: (state) => {
        if (state.status === 'ready') content = state.content.kind;
      },
    });
    await vi.waitFor(() => expect(content).toBe(expected));
    controller.dispose();
  });

  it('falls back to the plain view for a file that is not one', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'readExecutable').mockRejectedValue(new Error('not readable'));
    vi.spyOn(client, 'readFileRange').mockResolvedValue({ data: [104, 105], eof: true } as never);
    let content: string | undefined;
    const controller = createFileViewerController({
      client,
      entry: mockEntry('driver.sys'),
      update: (state) => {
        if (state.status === 'ready') content = state.content.kind;
      },
    });
    await vi.waitFor(() => expect(content).toBe('text'));
    controller.dispose();
  });
});
