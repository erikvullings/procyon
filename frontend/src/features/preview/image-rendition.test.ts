import { describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { EntrySummary } from '../../models';
import { resolvePreviewKind } from './content-preview';
import {
  detectImageDecodeSupport,
  NO_IMAGE_DECODE_SUPPORT,
  type ProbeImage,
} from './image-decode-support';
import { needsRendition, readViewerImageDataUri, screenRenditionEdge } from './image-rendition';

function entry(name: string): EntrySummary {
  return {
    id: name as EntrySummary['id'],
    name,
    kind: 'file',
    location: { providerId: 'mock', uri: `mock:///home/${name}` },
  } as EntrySummary;
}

/** A web view that decodes the sample types listed. */
function webView(...types: string[]): () => ProbeImage {
  return () => {
    const image: ProbeImage = {
      onload: null,
      onerror: null,
      naturalWidth: 0,
      set src(value: string) {
        const known = types.some((type) => value.startsWith(`data:image/${type};`));
        queueMicrotask(() => {
          if (!known) return image.onerror?.();
          image.naturalWidth = 1;
          image.onload?.();
        });
      },
      get src() {
        return '';
      },
    };
    return image;
  };
}

describe('image decode probe', () => {
  it('records each type on its own', async () => {
    await expect(detectImageDecodeSupport(webView('heic', 'tiff'))).resolves.toEqual({
      heic: true,
      tiff: true,
      avif: false,
    });
    await expect(detectImageDecodeSupport(webView('avif'))).resolves.toEqual({
      heic: false,
      tiff: false,
      avif: true,
    });
  });

  it('counts a web view that never answers as unable', async () => {
    vi.useFakeTimers();
    const probe = detectImageDecodeSupport(() => ({
      onload: null,
      onerror: null,
      naturalWidth: 0,
      src: '',
    }));
    await vi.advanceTimersByTimeAsync(5000);
    await expect(probe).resolves.toEqual(NO_IMAGE_DECODE_SUPPORT);
    vi.useRealTimers();
  });
});

describe('renditions', () => {
  const macos = { heic: true, tiff: true, avif: true };

  it('are asked for what the web view cannot show, and always for RAW and PSD', () => {
    for (const name of ['a.HEIC', 'b.tiff', 'c.avif']) {
      expect(needsRendition(entry(name), NO_IMAGE_DECODE_SUPPORT), name).toBe(true);
      expect(needsRendition(entry(name), macos), name).toBe(false);
    }
    for (const name of ['d.dng', 'e.cr3', 'f.psd']) {
      expect(needsRendition(entry(name), macos), name).toBe(true);
      expect(resolvePreviewKind(entry(name)), name).toBe('image');
    }
    expect(needsRendition(entry('g.jpg'), NO_IMAGE_DECODE_SUPPORT)).toBe(false);
  });

  it('fall back to the AVIF file itself where the backend cannot draw it', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getImageRendition').mockRejectedValue(new Error('no decoder'));
    const signal = new AbortController().signal;
    const read = (name: string) =>
      readViewerImageDataUri(client, entry(name), NO_IMAGE_DECODE_SUPPORT, signal);
    await expect(read('a.avif')).resolves.toMatch(/^data:image\/avif;base64,/);
    await expect(read('a.heic')).rejects.toThrow('no decoder');
  });

  it('render HEIC, TIFF, DNG and PSD files in the mock runtime', async () => {
    const client = new MockFileManagerClient();
    const spy = vi.spyOn(client, 'getImageRendition');
    for (const name of ['a.heic', 'b.tif', 'c.dng', 'd.psd']) {
      const uri = await readViewerImageDataUri(
        client,
        entry(name),
        NO_IMAGE_DECODE_SUPPORT,
        new AbortController().signal,
      );
      expect(uri, name).toMatch(/^data:image\/png;base64,/);
    }
    expect(spy.mock.calls[0]?.[1]).toEqual({ format: 'jpeg', maxPx: screenRenditionEdge() });
  });
});
