import type { Location } from '../../models/location';
import type { Operation } from '../../models/operation';
import { resolveBaseUrl } from '../fetch-mutator';
import {
  abortUpload,
  appendUploadChunk,
  createUpload,
  finishUpload,
  getUpload,
} from '../generated/file-manager-api';
import type { OperationConflictPolicyDto } from '../generated/models';
import { mediaTokenFor } from '../media-token';
import { expectStatus } from './http-call';
import { locationParameter } from './media-url';
import { operationFromDto } from './operation-mapping';

/**
 * Browser-host transfer between the person's computer and the server (task 0527): resumable
 * chunked upload, and download URLs the browser saves as files. Desktop hosts have native drag
 * in and out instead.
 */

/** Options of {@link uploadFileInChunks}. */
export interface UploadFileOptions {
  /** What to do when the folder already has this name; defaults to asking. */
  readonly conflictPolicy?: OperationConflictPolicyDto;
  /** Called after every stored chunk with the bytes the server holds. */
  readonly onProgress?: (receivedBytes: number, totalBytes: number) => void;
  readonly signal?: AbortSignal;
  /** Resolves when the next chunk may be sent; an upload is paused while it does not. */
  readonly whilePaused?: () => Promise<void>;
}

/** How often one chunk is retried (after asking the server where to resume) before giving up. */
const MAX_CHUNK_RETRIES = 3;

/**
 * Uploads `file` into `directory` in chunks and asks the server to deliver it. A chunk that
 * fails is retried from the offset the server reports, so a dropped connection costs one chunk,
 * not the file. Delivery goes through the operation engine, so conflicts ask and progress, pause
 * and cancel work as for any move. Resolves with that operation.
 */
export async function uploadFileInChunks(
  directory: Location,
  file: File,
  options: UploadFileOptions = {},
): Promise<Operation> {
  const { signal } = options;
  const started = await expectStatus(
    'createUpload',
    201,
    createUpload(
      {
        directory: { providerId: directory.providerId, uri: directory.uri },
        name: file.name,
        size: file.size,
      },
      signal === undefined ? {} : { signal },
    ),
  );
  const { id, chunkBytes } = started;
  let received = started.received;
  try {
    let failures = 0;
    while (received < file.size) {
      await options.whilePaused?.();
      signal?.throwIfAborted();
      const end = Math.min(received + chunkBytes, file.size);
      try {
        const stored = await expectStatus(
          'appendUploadChunk',
          200,
          appendUploadChunk(id, file.slice(received, end), {
            headers: { 'Content-Range': `bytes ${received}-${end - 1}/${file.size}` },
            ...(signal === undefined ? {} : { signal }),
          }),
        );
        received = stored.received;
        failures = 0;
        options.onProgress?.(received, file.size);
      } catch (error) {
        if (signal?.aborted === true || ++failures > MAX_CHUNK_RETRIES) throw error;
        // The chunk may or may not have landed: the server's count is the truth.
        const status = await expectStatus(
          'getUpload',
          200,
          getUpload(id, signal === undefined ? {} : { signal }),
        );
        received = status.received;
      }
    }
    const operation = await expectStatus(
      'finishUpload',
      201,
      finishUpload(
        id,
        { conflictPolicy: options.conflictPolicy ?? 'ask' },
        signal === undefined ? {} : { signal },
      ),
    );
    return operationFromDto(operation);
  } catch (error) {
    // Do not leave half a file in the server's staging area.
    await abortUpload(id).catch(() => undefined);
    throw error;
  }
}

/** A URL that makes the browser save `location` as a file (short-lived media token). */
export async function downloadUrl(location: Location): Promise<string> {
  const url = new URL(
    '/api/v1/download',
    resolveBaseUrl().length > 0 ? resolveBaseUrl() : 'http://placeholder.invalid',
  );
  const resource = locationParameter(location);
  url.searchParams.set('location', resource);
  return withToken(url, resource);
}

/** A URL that makes the browser save the selection as one ZIP, built on the fly by the server. */
export async function downloadZipUrl(locations: readonly Location[]): Promise<string> {
  const url = new URL(
    '/api/v1/download/zip',
    resolveBaseUrl().length > 0 ? resolveBaseUrl() : 'http://placeholder.invalid',
  );
  const resource = JSON.stringify(locations.map((l) => ({ providerId: l.providerId, uri: l.uri })));
  url.searchParams.set('locations', resource);
  return withToken(url, resource);
}

async function withToken(url: URL, resource: string): Promise<string> {
  const token = await mediaTokenFor('/api/v1/download', resource);
  if (token !== undefined && token.length > 0) url.searchParams.set('token', token);
  return resolveBaseUrl().length > 0 ? url.toString() : `${url.pathname}${url.search}`;
}
