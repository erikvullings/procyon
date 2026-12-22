import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { mediaTokenFor, resetMediaTokensForTests } from './media-token';
import { resetSessionTokenForTests, setSessionToken } from './session-token';

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

beforeEach(() => {
  resetSessionTokenForTests();
  resetMediaTokensForTests();
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('mediaTokenFor', () => {
  it('needs no token when the server holds no device token (development mode)', async () => {
    const fetchSpy = vi.fn();
    vi.stubGlobal('fetch', fetchSpy);

    expect(await mediaTokenFor('/api/v1/media')).toBeUndefined();
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it('mints a scoped token once and reuses it until shortly before it expires', async () => {
    vi.useFakeTimers();
    setSessionToken('v2.d.device');
    const fetchSpy = vi
      .fn()
      .mockImplementation(() =>
        Promise.resolve(jsonResponse(200, { token: `v2.m.${Date.now()}`, expiresInSeconds: 600 })),
      );
    vi.stubGlobal('fetch', fetchSpy);

    const first = await mediaTokenFor('/api/v1/media');
    expect(await mediaTokenFor('/api/v1/media')).toBe(first);
    expect(fetchSpy).toHaveBeenCalledTimes(1);
    expect(JSON.parse(String((fetchSpy.mock.calls[0] as [string, RequestInit])[1].body))).toEqual({
      path: '/api/v1/media',
    });

    vi.advanceTimersByTime(560_000);
    expect(await mediaTokenFor('/api/v1/media')).not.toBe(first);
    expect(fetchSpy).toHaveBeenCalledTimes(2);
  });

  it('mints a separate token for each file', async () => {
    setSessionToken('v2.d.device');
    let minted = 0;
    const fetchSpy = vi.fn().mockImplementation(() => {
      minted += 1;
      return Promise.resolve(jsonResponse(200, { token: `v2.m.${minted}`, expiresInSeconds: 600 }));
    });
    vi.stubGlobal('fetch', fetchSpy);

    expect(await mediaTokenFor('/api/v1/media', 'a')).toBe('v2.m.1');
    expect(await mediaTokenFor('/api/v1/media', 'b')).toBe('v2.m.2');
    expect(await mediaTokenFor('/api/v1/media', 'a')).toBe('v2.m.1');
    expect(JSON.parse(String((fetchSpy.mock.calls[1] as [string, RequestInit])[1].body))).toEqual({
      path: '/api/v1/media',
      resource: 'b',
    });
  });
});
