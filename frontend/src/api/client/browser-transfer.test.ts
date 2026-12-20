import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { resetMediaTokensForTests } from '../media-token';
import { resetSessionTokenForTests } from '../session-token';
import { downloadUrl, downloadZipUrl, uploadFileInChunks } from './browser-transfer';

const directory = { providerId: 'local', uri: 'file:///target' };

function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'content-type': 'application/json' },
  });
}

const operation = {
  id: '11111111-1111-1111-1111-111111111111',
  type: 'move',
  state: 'queued',
  sources: [],
  progress: { completedItems: 0, completedBytes: 0 },
  conflictPolicy: 'ask',
  createdAt: '2026-12-20T00:00:00Z',
  errors: [],
  undo: { available: false },
};

beforeEach(() => {
  resetSessionTokenForTests();
  resetMediaTokensForTests();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('uploadFileInChunks', () => {
  it('sends the file in ranged chunks and resumes from the server offset after a lost chunk', async () => {
    const calls: string[] = [];
    let chunkAttempts = 0;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string, init: RequestInit = {}) => {
        const method = init.method ?? 'GET';
        calls.push(
          `${method} ${url}${method === 'PUT' ? ` ${new Headers(init.headers).get('content-range')}` : ''}`,
        );
        if (method === 'POST' && url.endsWith('/uploads')) {
          return json(201, { id: 'u1', received: 0, size: 10, chunkBytes: 4 });
        }
        if (method === 'PUT') {
          chunkAttempts += 1;
          if (chunkAttempts === 2) throw new TypeError('network down');
          const end = Number(
            /-(\d+)\//.exec(new Headers(init.headers).get('content-range') ?? '')?.[1],
          );
          return json(200, { id: 'u1', received: end + 1, size: 10, chunkBytes: 4 });
        }
        if (method === 'GET') return json(200, { id: 'u1', received: 4, size: 10, chunkBytes: 4 });
        return json(201, operation);
      }),
    );
    const progress: number[] = [];

    const result = await uploadFileInChunks(directory, new File(['0123456789'], 'a.bin'), {
      onProgress: (received) => progress.push(received),
    });

    expect(result.id).toBe(operation.id);
    expect(progress).toEqual([4, 8, 10]);
    const ranges = calls
      .filter((call) => call.startsWith('PUT'))
      .map((call) => call.slice(call.indexOf('bytes')));
    // The second chunk is retried from the offset the server reports, not skipped or doubled.
    expect(ranges).toEqual(['bytes 0-3/10', 'bytes 4-7/10', 'bytes 4-7/10', 'bytes 8-9/10']);
    expect(calls.some((call) => call.endsWith('/uploads/u1/finish'))).toBe(true);
  });

  it('abandons the staged bytes when the upload fails for good', async () => {
    const calls: string[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url: string, init: RequestInit = {}) => {
        calls.push(`${init.method ?? 'GET'} ${url}`);
        if (init.method === 'POST')
          return json(201, { id: 'u1', received: 0, size: 3, chunkBytes: 4 });
        if (init.method === 'DELETE') return new Response(null, { status: 204 });
        return json(500, { code: 'stagingFailed', message: 'no' });
      }),
    );

    await expect(uploadFileInChunks(directory, new File(['abc'], 'a.bin'))).rejects.toThrow();

    expect(calls.at(-1)).toMatch(/^DELETE .*\/uploads\/u1$/);
  });
});

describe('download URLs', () => {
  it('points at the download route with the location, needing no token in development mode', async () => {
    const url = await downloadUrl(directory);

    expect(url.startsWith('/api/v1/download?location=')).toBe(true);
    expect(url).not.toContain('token=');
  });

  it('puts the selection in one ZIP URL', async () => {
    const url = new URL(await downloadZipUrl([directory, directory]), 'http://x');

    expect(url.pathname).toBe('/api/v1/download/zip');
    expect(JSON.parse(url.searchParams.get('locations') ?? '[]')).toHaveLength(2);
  });
});
