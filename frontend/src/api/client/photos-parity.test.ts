import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Location } from '../../models';

// Task 0425: the photo job, record, exclusion and search take the same DTOs over HTTP and Tauri,
// and the mock serves the same shapes.
const tauriInvoke = vi.hoisted(() => vi.fn());
const requests = vi.hoisted(() => ({
  start: vi.fn(),
  estimate: vi.fn(),
  get: vi.fn(),
  failures: vi.fn(),
  cancel: vi.fn(),
  record: vi.fn(),
  exclude: vi.fn(),
  search: vi.fn(),
  orphans: vi.fn(),
  companions: vi.fn(),
  writeBackPreview: vi.fn(),
  writeBackStart: vi.fn(),
  bySource: vi.fn(),
  selectBySource: vi.fn(),
  markMine: vi.fn(),
}));
vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {
    onmessage: (message: unknown) => void = () => undefined;
  },
  convertFileSrc: (path: string) => path,
  invoke: (...args: unknown[]) => tauriInvoke(...args),
}));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({}) }));
vi.mock('@tauri-apps/api/webview', () => ({ getCurrentWebview: () => ({}) }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '0.0.0' }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: async () => undefined }));
vi.mock('@tauri-apps/plugin-process', () => ({ relaunch: async () => undefined }));
vi.mock('../generated/file-manager-api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../generated/file-manager-api')>()),
  startPhotoJob: (...args: unknown[]) => requests.start(...args),
  estimatePhotoJob: (...args: unknown[]) => requests.estimate(...args),
  getPhotoJob: (...args: unknown[]) => requests.get(...args),
  getPhotoJobFailures: (...args: unknown[]) => requests.failures(...args),
  cancelPhotoJob: (...args: unknown[]) => requests.cancel(...args),
  getPhotoRecord: (...args: unknown[]) => requests.record(...args),
  excludePhotoFolder: (...args: unknown[]) => requests.exclude(...args),
  searchPhotos: (...args: unknown[]) => requests.search(...args),
  getPhotoOrphans: (...args: unknown[]) => requests.orphans(...args),
  getOperationCompanions: (...args: unknown[]) => requests.companions(...args),
  previewPhotoWriteBack: (...args: unknown[]) => requests.writeBackPreview(...args),
  startPhotoWriteBack: (...args: unknown[]) => requests.writeBackStart(...args),
  listPhotosBySource: (...args: unknown[]) => requests.bySource(...args),
  selectPhotosBySource: (...args: unknown[]) => requests.selectBySource(...args),
  markPhotosMine: (...args: unknown[]) => requests.markMine(...args),
}));

import { HttpFileManagerClient } from './http-file-manager-client';
import { MockFileManagerClient } from './mock-file-manager-client';
import { TauriFileManagerClient } from './tauri-file-manager-client';

const root: Location = { providerId: 'local', uri: 'file:///photos' };
const ok = (status: number, data?: unknown) => ({ status, data, headers: new Headers() });

describe('photo client parity', () => {
  beforeEach(() => {
    tauriInvoke.mockReset();
    for (const request of Object.values(requests)) request.mockReset();
  });

  it('starts a job with the same request body and returns the job id', async () => {
    requests.start.mockResolvedValue(ok(201, { jobId: 'j1' }));
    tauriInvoke.mockResolvedValue({ jobId: 'j1' });
    expect(await new HttpFileManagerClient().startPhotoJob(root)).toBe('j1');
    expect(await new TauriFileManagerClient().startPhotoJob(root)).toBe('j1');
    expect(requests.start.mock.calls[0]?.[0]).toEqual({ root, captions: false });
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'start_photo_job',
      { request: { root, captions: false } },
    ]);
  });

  it('asks for captions the same way on both adapters, for the estimate and the job', async () => {
    requests.start.mockResolvedValue(ok(201, { jobId: 'j1' }));
    requests.estimate.mockResolvedValue(ok(200, {}));
    tauriInvoke.mockResolvedValue({ jobId: 'j1' });
    const options = { captions: true };
    await new HttpFileManagerClient().startPhotoJob(root, options);
    await new TauriFileManagerClient().startPhotoJob(root, options);
    await new HttpFileManagerClient().estimatePhotoJob(root, options);
    await new TauriFileManagerClient().estimatePhotoJob(root, options);
    expect(requests.start.mock.calls[0]?.[0]).toEqual({ root, captions: true });
    expect(requests.estimate.mock.calls[0]?.[0]).toEqual({ root, captions: true });
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'start_photo_job',
      { request: { root, captions: true } },
    ]);
    expect(tauriInvoke.mock.calls[1]?.slice(0, 2)).toEqual([
      'estimate_photo_job',
      { request: { root, captions: true } },
    ]);
  });

  it('pages failures with the same offset and limit', async () => {
    const page = { jobId: 'j1', offset: 5, limit: 10, total: 0, hasMore: false, failures: [] };
    requests.failures.mockResolvedValue(ok(200, page));
    tauriInvoke.mockResolvedValue(page);
    expect(
      await new HttpFileManagerClient().getPhotoJobFailures('j1', { offset: 5, limit: 10 }),
    ).toEqual(page);
    expect(
      await new TauriFileManagerClient().getPhotoJobFailures('j1', { offset: 5, limit: 10 }),
    ).toEqual(page);
    expect(requests.failures.mock.calls[0]?.slice(0, 2)).toEqual(['j1', { offset: 5, limit: 10 }]);
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'get_photo_job_failures',
      { jobId: 'j1', offset: 5, limit: 10 },
    ]);
  });

  it('reads a record as undefined when the index has none', async () => {
    requests.record.mockResolvedValue(ok(200, { record: null }));
    tauriInvoke.mockResolvedValue({ record: null });
    expect(await new HttpFileManagerClient().getPhotoRecord(root)).toBeUndefined();
    expect(await new TauriFileManagerClient().getPhotoRecord(root)).toBeUndefined();
  });

  it('turns search hits into tagged photo hits on both adapters', async () => {
    const body = { hits: [{ location: root, score: 0.5 }] };
    requests.search.mockResolvedValue(ok(200, body));
    tauriInvoke.mockResolvedValue(body);
    const expected = [{ kind: 'photo', location: root, score: 0.5 }];
    expect(await new HttpFileManagerClient().searchPhotos('beach', 5)).toEqual(expected);
    expect(await new TauriFileManagerClient().searchPhotos('beach', 5)).toEqual(expected);
    expect(requests.search.mock.calls[0]?.[0]).toEqual({ query: 'beach', limit: 5 });
  });

  it('sends exclusion and estimate through both', async () => {
    requests.exclude.mockResolvedValue(ok(200, { removed: 3 }));
    tauriInvoke.mockResolvedValue({ removed: 3 });
    expect(await new HttpFileManagerClient().excludePhotoFolder(root)).toEqual({ removed: 3 });
    expect(await new TauriFileManagerClient().excludePhotoFolder(root)).toEqual({ removed: 3 });
    expect(requests.exclude.mock.calls[0]?.[0]).toEqual({ location: root });
  });

  it('serves fixtures from the mock with the same shapes', async () => {
    const mock = new MockFileManagerClient({ latencyMs: 0 });
    const estimate = await mock.estimatePhotoJob(root);
    expect(estimate.unavailableStages[0]?.reason).toBe('needsGemmaImageLibrary');
    const jobId = await mock.startPhotoJob(root);
    expect((await mock.getPhotoJob(jobId)).jobId).toBe(jobId);
    expect((await mock.getPhotoJob(jobId)).captionsPending).toBe(0);
    const captionJob = await mock.startPhotoJob(root, { captions: true });
    const captioning = await mock.getPhotoJob(captionJob);
    expect(captioning.captionsPending).toBeGreaterThan(0);
    expect(captioning.unavailableStages.map((stage) => stage.reason)).toContain('needsVisionModel');
    expect((await mock.getPhotoRecord(root))?.tags.map((tag) => tag.source)).toEqual([
      'xmp',
      'generated',
      'generated',
    ]);
    const hits = await mock.searchPhotos('beach');
    expect(hits.every((hit) => hit.kind === 'photo')).toBe(true);
    await expect(mock.searchPhotos('  ')).rejects.toMatchObject({ code: 'invalidRequest' });
    await expect(mock.getPhotoJob('unknown')).rejects.toMatchObject({ code: 'notFound' });
  });

  it('lists orphaned sidecars with the same request on both adapters (task 0432)', async () => {
    const sidecar: Location = { providerId: 'local', uri: 'file:///photos/gone.jpg.xmp' };
    const page = { total: 1, orphans: [sidecar] };
    requests.orphans.mockResolvedValue(ok(200, page));
    tauriInvoke.mockResolvedValue(page);
    expect(await new HttpFileManagerClient().getPhotoOrphans(root, { limit: 5 })).toEqual(page);
    expect(await new TauriFileManagerClient().getPhotoOrphans(root, { limit: 5 })).toEqual(page);
    expect(requests.orphans.mock.calls[0]?.[0]).toEqual({ root, offset: 0, limit: 5 });
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'get_photo_orphans',
      { request: { root, offset: 0, limit: 5 } },
    ]);
    const mock = await new MockFileManagerClient({ latencyMs: 0 }).getPhotoOrphans(root);
    expect(mock.total).toBe(mock.orphans.length);
  });

  it('previews and starts a write-back with the same request on both adapters (task 0428)', async () => {
    const photo: Location = { providerId: 'local', uri: 'file:///photos/a.jpg' };
    const options = {
      target: 'sidecar',
      includeGeneratedTags: true,
      sidecarNaming: 'photoNameXmp',
      acceptEmbeddedWarning: false,
    } as const;
    const preview = { photos: [] };
    requests.writeBackPreview.mockResolvedValue(ok(200, preview));
    tauriInvoke.mockResolvedValue(preview);
    expect(await new HttpFileManagerClient().previewPhotoWriteBack([photo], options)).toEqual(
      preview,
    );
    expect(await new TauriFileManagerClient().previewPhotoWriteBack([photo], options)).toEqual(
      preview,
    );
    expect(requests.writeBackPreview.mock.calls[0]?.[0]).toEqual({ photos: [photo], options });
    expect(tauriInvoke.mock.calls.at(-1)?.slice(0, 2)).toEqual([
      'preview_photo_write_back',
      { request: { photos: [photo], options } },
    ]);

    requests.writeBackStart.mockResolvedValue(ok(201, { leftOut: [] }));
    tauriInvoke.mockResolvedValue({ leftOut: [] });
    expect(await new HttpFileManagerClient().startPhotoWriteBack([photo], options)).toEqual({
      leftOut: [],
    });
    expect(await new TauriFileManagerClient().startPhotoWriteBack([photo], options)).toEqual({
      leftOut: [],
    });
    expect(tauriInvoke.mock.calls.at(-1)?.[0]).toBe('start_photo_write_back');

    const mock = new MockFileManagerClient({ latencyMs: 0 });
    const started = await mock.startPhotoWriteBack([photo], options);
    expect(started.operation?.kind).toBe('writeBackPhotoAnnotations');
    const raw: Location = { providerId: 'local', uri: 'file:///photos/r.cr2' };
    const refused = await mock.startPhotoWriteBack([raw], { ...options, target: 'embedded' });
    expect(refused.operation).toBeUndefined();
    expect(refused.leftOut[0]?.refusal).toBe('rawNotEmbeddable');
  });

  it('asks which companions follow a delete on both adapters and the mock', async () => {
    const photo: Location = { providerId: 'local', uri: 'file:///photos/a.jpg' };
    const body = {
      primaryCount: 1,
      companions: [{ primary: photo, location: { ...photo, uri: `${photo.uri}.xmp` } }],
    };
    requests.companions.mockResolvedValue(ok(200, body));
    tauriInvoke.mockResolvedValue(body);
    expect(await new HttpFileManagerClient().getOperationCompanions('delete', [photo])).toEqual(
      body,
    );
    expect(await new TauriFileManagerClient().getOperationCompanions('delete', [photo])).toEqual(
      body,
    );
    expect(requests.companions.mock.calls[0]?.[0]).toEqual({
      operationType: 'delete',
      sources: [photo],
    });
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'get_operation_companions',
      { request: { operationType: 'delete', sources: [photo] } },
    ]);
    const mock = new MockFileManagerClient({ latencyMs: 0 });
    expect(await mock.getOperationCompanions('trash', [photo])).toEqual(body);
  });

  it('lists, selects and marks photos by source with the same bodies on both adapters', async () => {
    const filter = { sources: ['messaging' as const], folder: root, recursive: true };
    const body = {
      filter: {
        sources: ['messaging'],
        folder: root,
        recursive: true,
        includeMine: false,
      },
    };
    const page = { entries: [], totalCount: 0, totalSizeBytes: 0, offset: 5, hasMore: false };
    requests.bySource.mockResolvedValue(ok(200, page));
    tauriInvoke.mockResolvedValue(page);
    expect(
      await new HttpFileManagerClient().listPhotosBySource(filter, { offset: 5, limit: 10 }),
    ).toEqual(page);
    expect(
      await new TauriFileManagerClient().listPhotosBySource(filter, { offset: 5, limit: 10 }),
    ).toEqual(page);
    expect(requests.bySource.mock.calls[0]?.[0]).toEqual({ ...body, offset: 5, limit: 10 });
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'list_photos_by_source',
      { request: { ...body, offset: 5, limit: 10 } },
    ]);

    tauriInvoke.mockReset();
    const selection = { locations: [root], totalCount: 1, totalSizeBytes: 9, truncated: false };
    requests.selectBySource.mockResolvedValue(ok(200, selection));
    tauriInvoke.mockResolvedValue(selection);
    expect(await new HttpFileManagerClient().selectPhotosBySource(filter)).toEqual(selection);
    expect(await new TauriFileManagerClient().selectPhotosBySource(filter)).toEqual(selection);
    expect(requests.selectBySource.mock.calls[0]?.[0]).toEqual(body);
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'select_photos_by_source',
      { request: body },
    ]);

    tauriInvoke.mockReset();
    requests.markMine.mockResolvedValue(ok(200, { changed: 2 }));
    tauriInvoke.mockResolvedValue({ changed: 2 });
    expect(await new HttpFileManagerClient().markPhotosMine([root], true)).toBe(2);
    expect(await new TauriFileManagerClient().markPhotosMine([root], true)).toBe(2);
    expect(requests.markMine.mock.calls[0]?.[0]).toEqual({ locations: [root], mine: true });
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'mark_photos_mine',
      { request: { locations: [root], mine: true } },
    ]);
  });

  it('serves the same source shapes from the mock, and "mine" leaves a photo out', async () => {
    const mock = new MockFileManagerClient({ latencyMs: 0 });
    const filter = { sources: ['messaging' as const], folder: root };
    const page = await mock.listPhotosBySource(filter, { limit: 2 });
    expect(page.entries).toHaveLength(2);
    expect(page.hasMore).toBe(true);
    expect(page.entries.every((entry) => entry.source === 'messaging')).toBe(true);
    const times = page.entries.map((entry) => entry.timeMs ?? 0);
    expect(times).toEqual([...times].sort((a, b) => b - a));
    const everything = await mock.selectPhotosBySource(filter);
    expect(everything.totalCount).toBe(page.totalCount);
    const first = everything.locations[0];
    expect(first).toBeDefined();
    if (!first) return;
    expect(await mock.markPhotosMine([first], true)).toBe(1);
    expect((await mock.selectPhotosBySource(filter)).totalCount).toBe(everything.totalCount - 1);
    expect((await mock.listPhotosBySource({ ...filter, includeMine: true })).totalCount).toBe(
      everything.totalCount,
    );
    expect(await mock.markPhotosMine([first], false)).toBe(1);
  });
});
