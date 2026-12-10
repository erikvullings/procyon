import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Location } from '../../models';

// Task 0427: the faces component, clusters and people search take the same DTOs over HTTP and
// Tauri, and the mock serves the same shapes.
const tauriInvoke = vi.hoisted(() => vi.fn());
const requests = vi.hoisted(() => ({
  component: vi.fn(),
  enable: vi.fn(),
  list: vi.fn(),
  name: vi.fn(),
  merge: vi.fn(),
  split: vi.fn(),
  reject: vi.fn(),
  crop: vi.fn(),
  people: vi.fn(),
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
  getFacesComponent: (...args: unknown[]) => requests.component(...args),
  enableFaces: (...args: unknown[]) => requests.enable(...args),
  listFaceClusters: (...args: unknown[]) => requests.list(...args),
  nameFaceCluster: (...args: unknown[]) => requests.name(...args),
  mergeFaceClusters: (...args: unknown[]) => requests.merge(...args),
  splitFaceCluster: (...args: unknown[]) => requests.split(...args),
  rejectFaces: (...args: unknown[]) => requests.reject(...args),
  getFaceCrop: (...args: unknown[]) => requests.crop(...args),
  searchPhotosOfPerson: (...args: unknown[]) => requests.people(...args),
}));

import { HttpFileManagerClient } from './http-file-manager-client';
import { MockFileManagerClient } from './mock-file-manager-client';
import { TauriFileManagerClient } from './tauri-file-manager-client';

const photo: Location = { providerId: 'local', uri: 'file:///photos/a.jpg' };
const ok = (status: number, data?: unknown) => ({ status, data, headers: new Headers() });

describe('faces client parity', () => {
  beforeEach(() => {
    tauriInvoke.mockReset();
    for (const request of Object.values(requests)) request.mockReset();
  });

  it('reads the component and opts in with the same request', async () => {
    const status = { packs: [], removalPending: false, workerReady: false, clusterCount: 0 };
    requests.component.mockResolvedValue(ok(200, status));
    requests.enable.mockResolvedValue(ok(200, status));
    tauriInvoke.mockResolvedValue(status);
    expect(await new HttpFileManagerClient().getFacesComponent()).toEqual(status);
    expect(await new TauriFileManagerClient().getFacesComponent()).toEqual(status);
    const request = { pack: 'higherAccuracy' as const, acceptLicence: true };
    await new HttpFileManagerClient().enableFaces(request);
    await new TauriFileManagerClient().enableFaces(request);
    expect(requests.enable.mock.calls[0]?.[0]).toEqual(request);
    expect(tauriInvoke.mock.calls[1]?.slice(0, 2)).toEqual(['enable_faces', { request }]);
  });

  it('lists, names, merges, splits and rejects with the same DTOs', async () => {
    const page = { total: 0, clusters: [] };
    requests.list.mockResolvedValue(ok(200, page));
    requests.name.mockResolvedValue(ok(204));
    requests.merge.mockResolvedValue(ok(204));
    requests.split.mockResolvedValue(ok(200, { clusterId: 9 }));
    requests.reject.mockResolvedValue(ok(200, { rejected: 2 }));
    const http = new HttpFileManagerClient();
    expect(await http.listFaceClusters({ offset: 5, limit: 10 })).toEqual(page);
    await http.nameFaceCluster(1, 'Anna');
    await http.mergeFaceClusters(1, [2, 3]);
    expect(await http.splitFaceCluster(1, ['f1'])).toBe(9);
    expect(await http.rejectFaces({ clusterId: 4 })).toEqual({ rejected: 2 });
    expect(requests.list.mock.calls[0]?.[0]).toEqual({ offset: 5, limit: 10 });
    expect(requests.name.mock.calls[0]?.[0]).toEqual({ clusterId: 1, name: 'Anna' });
    expect(requests.merge.mock.calls[0]?.[0]).toEqual({ targetId: 1, sourceIds: [2, 3] });
    expect(requests.split.mock.calls[0]?.[0]).toEqual({ clusterId: 1, faceIds: ['f1'] });
    expect(requests.reject.mock.calls[0]?.[0]).toEqual({ faceIds: [], clusterId: 4 });

    tauriInvoke.mockImplementation(async (command: string) =>
      command === 'split_face_cluster'
        ? { clusterId: 9 }
        : command === 'reject_faces'
          ? { rejected: 2 }
          : command === 'list_face_clusters'
            ? page
            : undefined,
    );
    const tauri = new TauriFileManagerClient();
    expect(await tauri.listFaceClusters({ offset: 5, limit: 10 })).toEqual(page);
    await tauri.nameFaceCluster(1, 'Anna');
    await tauri.mergeFaceClusters(1, [2, 3]);
    expect(await tauri.splitFaceCluster(1, ['f1'])).toBe(9);
    expect(await tauri.rejectFaces({ clusterId: 4 })).toEqual({ rejected: 2 });
    const calls = tauriInvoke.mock.calls.map((call) => call.slice(0, 2));
    expect(calls).toEqual([
      ['list_face_clusters', { request: { offset: 5, limit: 10 } }],
      ['name_face_cluster', { request: { clusterId: 1, name: 'Anna' } }],
      ['merge_face_clusters', { request: { targetId: 1, sourceIds: [2, 3] } }],
      ['split_face_cluster', { request: { clusterId: 1, faceIds: ['f1'] } }],
      ['reject_faces', { request: { faceIds: [], clusterId: 4 } }],
    ]);
  });

  it('returns crops as bytes and undefined when there is none', async () => {
    requests.crop.mockResolvedValue({
      status: 200,
      data: new Blob([new Uint8Array([1, 2, 3])]),
      headers: new Headers(),
    });
    tauriInvoke.mockResolvedValue([1, 2, 3]);
    expect(await new HttpFileManagerClient().getFaceCrop('f1', 64)).toEqual(
      new Uint8Array([1, 2, 3]),
    );
    expect(await new TauriFileManagerClient().getFaceCrop('f1', 64)).toEqual(
      new Uint8Array([1, 2, 3]),
    );
    expect(requests.crop.mock.calls[0]?.slice(0, 2)).toEqual(['f1', { edge: 64 }]);
    expect(tauriInvoke.mock.calls[0]?.slice(0, 2)).toEqual([
      'get_face_crop',
      { faceId: 'f1', edge: 64 },
    ]);
    requests.crop.mockRejectedValue(new Error('gone'));
    expect(await new HttpFileManagerClient().getFaceCrop('f1')).toBeUndefined();
  });

  it('turns people search hits into tagged photo hits on both adapters', async () => {
    const body = { hits: [{ location: photo, score: 1 }] };
    requests.people.mockResolvedValue(ok(200, body));
    tauriInvoke.mockResolvedValue(body);
    const expected = [{ kind: 'photo', location: photo, score: 1 }];
    expect(await new HttpFileManagerClient().searchPhotosOfPerson('photos with Anna', 5)).toEqual(
      expected,
    );
    expect(await new TauriFileManagerClient().searchPhotosOfPerson('photos with Anna', 5)).toEqual(
      expected,
    );
    expect(requests.people.mock.calls[0]?.[0]).toEqual({ query: 'photos with Anna', limit: 5 });
  });

  it('serves a consistent component and cluster lifecycle from the mock', async () => {
    const mock = new MockFileManagerClient({ latencyMs: 0 });
    await expect(mock.enableFaces({ pack: 'higherAccuracy' })).rejects.toMatchObject({
      code: 'invalidRequest',
    });
    await mock.enableFaces({ pack: 'default' });
    expect((await mock.installFaces()).installed).toBe('default');
    const page = await mock.listFaceClusters();
    expect(page.total).toBe(page.clusters.length);
    const first = page.clusters[0];
    if (first === undefined) throw new Error('no mock cluster');
    await mock.nameFaceCluster(first.id, ' Anna ');
    expect((await mock.searchPhotosOfPerson('anna')).every((hit) => hit.kind === 'photo')).toBe(
      true,
    );
    expect(await mock.searchPhotosOfPerson('nobody')).toEqual([]);
    const created = await mock.splitFaceCluster(first.id, ['f']);
    expect(created).not.toBe(first.id);
    await mock.mergeFaceClusters(first.id, [created]);
    expect((await mock.listFaceClusters()).total).toBe(page.total);
    expect(await mock.rejectFaces({ clusterId: first.id })).toEqual({ rejected: first.faceCount });
    expect(await mock.removeFacesComponent()).toEqual({ workerDataErased: true });
    expect((await mock.getFacesComponent()).enabled).toBeUndefined();
    await expect(mock.nameFaceCluster(999, 'x')).rejects.toMatchObject({ code: 'notFound' });
  });
});
