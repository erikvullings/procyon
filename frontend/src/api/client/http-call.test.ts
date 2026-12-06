import { describe, expect, it } from 'vitest';

import { ApiError } from '../fetch-mutator';
import { expectStatus, init } from './http-call';

describe('init', () => {
  it('is undefined without a signal and wraps one when given', () => {
    const controller = new AbortController();

    expect(init(undefined)).toBeUndefined();
    expect(init(controller.signal)).toEqual({ signal: controller.signal });
  });
});

describe('expectStatus', () => {
  it('returns the data of a response with the expected status', async () => {
    await expect(
      expectStatus('listThings', 200, Promise.resolve({ status: 200 as const, data: ['a'] })),
    ).resolves.toEqual(['a']);
  });

  it('accepts an empty 204 response', async () => {
    await expect(
      expectStatus('deleteThing', 204, Promise.resolve({ status: 204 as const, data: undefined })),
    ).resolves.toBeUndefined();
  });

  it('turns an undocumented success status into an unexpectedResponse ApiError naming the operation', async () => {
    const response = Promise.resolve({ status: 202 as number, data: null });

    const failure = await expectStatus('createThing', 201, response).catch(
      (error: unknown) => error,
    );

    expect(failure).toBeInstanceOf(ApiError);
    expect(failure).toMatchObject({
      status: 202,
      code: 'unexpectedResponse',
      message: 'Unexpected createThing response status: 202',
    });
  });

  it('lets a rejected request (a mutator ApiError, an abort) propagate unchanged', async () => {
    const abort = new DOMException('aborted', 'AbortError');

    await expect(
      expectStatus('listThings', 200, Promise.reject<{ status: 200; data: unknown }>(abort)),
    ).rejects.toBe(abort);
  });
});
