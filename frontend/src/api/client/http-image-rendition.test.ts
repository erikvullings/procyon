import { afterEach, describe, expect, it, vi } from 'vitest';

import { HttpFileManagerClient } from './http-file-manager-client';

describe('HTTP image renditions', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('asks for the size and format wanted and returns the bytes', async () => {
    const fetched = vi.fn(
      async (_url: unknown, _init?: RequestInit) =>
        new Response(new Uint8Array([1, 2, 3]), {
          status: 200,
          headers: { 'content-type': 'image/jpeg' },
        }),
    );
    vi.stubGlobal('fetch', fetched);

    const bytes = await new HttpFileManagerClient().getImageRendition(
      { providerId: 'local', uri: 'file:///tmp/a.psd' },
      { format: 'jpeg', maxPx: 2048 },
    );

    expect([...bytes]).toEqual([1, 2, 3]);
    const url = new URL(String(fetched.mock.calls[0]?.[0]), 'http://localhost');
    expect(url.pathname).toBe('/api/v1/renditions');
    expect(Object.fromEntries(url.searchParams)).toEqual({
      uri: 'file:///tmp/a.psd',
      maxPx: '2048',
      format: 'jpeg',
    });
  });
});
