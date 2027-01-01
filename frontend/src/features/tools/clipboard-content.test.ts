import { describe, expect, it, vi } from 'vitest';

import { contentFromPaste, readClipboardContent } from './clipboard-content';

function transfer(data: Record<string, string>, files: File[] = []): DataTransfer {
  return {
    getData: (type: string) => data[type] ?? '',
    files: files as unknown as FileList,
  } as DataTransfer;
}

const png = () => new File([Uint8Array.of(0x89, 0x50)], 'shot.png', { type: 'image/png' });

describe('pasted content', () => {
  it('takes plain text, also from a rich text copy', async () => {
    await expect(
      contentFromPaste(transfer({ 'text/plain': 'bold', 'text/html': '<b>bold</b>' })),
    ).resolves.toEqual({ kind: 'text', text: 'bold' });
  });

  it('prefers formatted text over the picture an office program adds', async () => {
    await expect(
      contentFromPaste(transfer({ 'text/plain': 'A1', 'text/html': '<td>A1</td>' }, [png()])),
    ).resolves.toEqual({ kind: 'text', text: 'A1' });
  });

  it('takes a single image as an image', async () => {
    await expect(contentFromPaste(transfer({}, [png()]))).resolves.toEqual({
      kind: 'image',
      mime: 'image/png',
      bytes: Uint8Array.of(0x89, 0x50),
    });
  });

  it('lists other files by name', async () => {
    const files = [new File(['a'], 'a.txt'), png()];
    await expect(contentFromPaste(transfer({}, files))).resolves.toEqual({
      kind: 'files',
      names: ['a.txt', 'shot.png'],
    });
  });

  it('answers nothing for an empty paste', async () => {
    await expect(contentFromPaste(transfer({}))).resolves.toBeUndefined();
  });
});

describe('reading the clipboard', () => {
  it('prefers copied files the host knows about', async () => {
    const readText = vi.fn();
    await expect(
      readClipboardContent(() => Promise.resolve(['/tmp/a.txt']), { readText }),
    ).resolves.toEqual({ kind: 'files', names: ['/tmp/a.txt'] });
    expect(readText).not.toHaveBeenCalled();
  });

  it('reads an image, then text', async () => {
    const item = {
      types: ['image/png'],
      getType: () => Promise.resolve(png() as Blob),
    } as unknown as ClipboardItem;
    await expect(
      readClipboardContent(undefined, {
        read: () => Promise.resolve([item]),
        readText: vi.fn(),
      }),
    ).resolves.toMatchObject({ kind: 'image', mime: 'image/png' });
    await expect(
      readClipboardContent(undefined, { readText: () => Promise.resolve('hi') }),
    ).resolves.toEqual({ kind: 'text', text: 'hi' });
  });

  it('fails when the host may not read, so the paste box can take over', async () => {
    await expect(readClipboardContent(undefined, undefined)).rejects.toThrow();
  });
});
