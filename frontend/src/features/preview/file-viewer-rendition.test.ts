import { describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { EntrySummary } from '../../models';
import {
  createFileViewerController,
  type FileViewerImageContent,
  type FileViewerState,
} from './file-viewer-controller';
import { screenRenditionEdge } from './image-rendition';

function entry(name: string): EntrySummary {
  return {
    id: name,
    name,
    kind: 'file',
    location: { providerId: 'mock', uri: `mock:///home/${name}` },
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  } as unknown as EntrySummary;
}

function open(name: string, client: MockFileManagerClient) {
  const states: FileViewerState[] = [];
  const controller = createFileViewerController({
    client,
    entry: entry(name),
    update: (state) => states.push(state),
  });
  const image = (): FileViewerImageContent | undefined => {
    const state = states.at(-1);
    return state?.status === 'ready' && state.content.kind === 'image' ? state.content : undefined;
  };
  return { controller, states, image };
}

describe('viewer renditions', () => {
  it('shows a screen-sized rendition, and fetches the full one once on zooming in', async () => {
    const client = new MockFileManagerClient();
    const renditions = vi.spyOn(client, 'getImageRendition');
    const { controller, image } = open('photo.dng', client);
    await vi.waitFor(() => expect(image()?.screenSized).toBe(true));
    expect(renditions).toHaveBeenCalledTimes(1);
    expect(renditions.mock.calls[0]?.[1]).toEqual({
      format: 'jpeg',
      maxPx: screenRenditionEdge(),
    });

    controller.zoomIn();
    controller.zoomIn();
    await vi.waitFor(() => expect(image()?.screenSized).toBeUndefined());
    expect(renditions).toHaveBeenCalledTimes(2);
    expect(renditions.mock.calls[1]?.[1]).toEqual({ format: 'jpeg' });
    expect(image()?.fitToContainer).toBe(false);
    controller.dispose();
  });

  it('never asks for a rendition of a picture the web view shows itself', async () => {
    const client = new MockFileManagerClient();
    const renditions = vi.spyOn(client, 'getImageRendition');
    const { controller, image } = open('photo.png', client);
    await vi.waitFor(() => expect(image()).toBeDefined());
    controller.zoomIn();
    expect(renditions).not.toHaveBeenCalled();
    controller.dispose();
  });

  it('keeps the screen-sized picture when the full one cannot be made', async () => {
    const client = new MockFileManagerClient();
    const { controller, image } = open('photo.psd', client);
    await vi.waitFor(() => expect(image()?.screenSized).toBe(true));
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    vi.spyOn(client, 'getImageRendition').mockRejectedValue(new Error('gone'));
    controller.zoomIn();
    await vi.waitFor(() => expect(warn).toHaveBeenCalled());
    expect(image()?.screenSized).toBe(true);
    warn.mockRestore();
    controller.dispose();
  });

  it('copies the full-size picture, not the screen-sized one', async () => {
    const written: Record<string, Promise<Blob>>[] = [];
    class FakeClipboardItem {
      constructor(readonly items: Record<string, Promise<Blob>>) {}
    }
    vi.stubGlobal('ClipboardItem', FakeClipboardItem);
    vi.stubGlobal('navigator', {
      clipboard: {
        write: async (items: FakeClipboardItem[]) => {
          written.push(...items.map((item) => item.items));
        },
      },
    });
    const client = new MockFileManagerClient();
    const renditions = vi.spyOn(client, 'getImageRendition');
    const { controller, image } = open('photo.psd', client);
    await vi.waitFor(() => expect(image()?.screenSized).toBe(true));
    renditions.mockResolvedValue(new Uint8Array([0x89, 0x50, 0x4e, 0x47]));

    await controller.copyContent();

    expect(renditions.mock.calls.at(-1)?.[1]).toEqual({ format: 'png' });
    const blob = await written[0]?.['image/png'];
    expect(blob?.size).toBe(4);
    vi.unstubAllGlobals();
    controller.dispose();
  });

  it('says in the person’s language that a picture cannot be shown', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getImageRendition').mockRejectedValue(new Error('gone'));
    const { controller, states } = open('photo.heic', client);
    await vi.waitFor(() => expect(states.at(-1)?.status).toBe('error'));
    expect(states.at(-1)).toMatchObject({ message: expect.stringContaining('cannot be shown') });
    controller.dispose();
  });
});
