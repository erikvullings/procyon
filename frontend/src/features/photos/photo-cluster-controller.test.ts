import { describe, expect, it, vi } from 'vitest';
import type {
  EntrySummary,
  Location,
  Operation,
  PhotoClusterOptions,
  PhotoClusters,
} from '../../models';
import { clusterBaseName, uniqueFolderNames } from './photo-cluster-apply';
import {
  DEFAULT_CLUSTER_OPTIONS,
  normalisedOptions,
  PhotoClusterController,
} from './photo-cluster-controller';

const FOLDER = { providerId: 'mock', uri: 'mock:///photos/Holiday' };

function entry(name: string, kind: 'file' | 'directory' = 'file'): EntrySummary {
  return {
    id: name,
    name,
    kind,
    mimeType: 'image/jpeg',
    location: { providerId: 'mock', uri: `mock:///photos/Holiday/${name}` },
  } as unknown as EntrySummary;
}

function answer(...clusters: number[]): PhotoClusters {
  return {
    clusters: [...new Set(clusters)].map((index) => ({
      index,
      size: clusters.filter((cluster) => cluster === index).length,
      representative: { providerId: 'mock', uri: 'mock:///photos/Holiday/a.jpg' },
      topTags: [],
    })),
    points: clusters.map((cluster, index) => ({
      location: { providerId: 'mock', uri: `mock:///photos/Holiday/${index}.jpg` },
      x: 0,
      y: 0,
      cluster,
    })),
    skipped: 0,
  };
}

const ops = {
  createDirectory: vi.fn(
    async (_at: Location, _name: string, _intermediates: boolean) =>
      ({ id: 'op' }) as unknown as Operation,
  ),
  move: vi.fn(
    async (_sources: readonly Location[], _to: Location): Promise<Operation | undefined> =>
      undefined,
  ),
  listOperations: vi.fn(async (): Promise<readonly Operation[]> => []),
};

function setup(result: PhotoClusters = answer(0, 0, 1)) {
  const getPhotoClusters = vi.fn(
    async (_photos: unknown, _options: PhotoClusterOptions): Promise<PhotoClusters> => result,
  );
  const controller = new PhotoClusterController({
    client: { getPhotoClusters } as never,
    ops: () => ops,
    notify: vi.fn(),
  });
  return { controller, getPhotoClusters, ops };
}

async function settle(): Promise<void> {
  for (let turn = 0; turn < 20; turn++) await Promise.resolve();
}

describe('PhotoClusterController', () => {
  it('groups only the photos of a listing with the default settings and shows the map', async () => {
    const { controller, getPhotoClusters } = setup();
    controller.start(FOLDER, [entry('a.jpg'), entry('notes.txt'), entry('sub', 'directory')]);
    await settle();

    const [photos, options] = getPhotoClusters.mock.calls[0] ?? [];
    expect(photos).toEqual([{ providerId: 'mock', uri: 'mock:///photos/Holiday/a.jpg' }]);
    expect(options).toEqual(DEFAULT_CLUSTER_OPTIONS);
    expect(controller.state.phase).toBe('ready');
    expect(controller.state.visible).toBe(true);
  });

  it('keeps changed settings for the next run and clears the selection when it regroups', async () => {
    const { controller, getPhotoClusters } = setup();
    controller.start(FOLDER, [entry('a.jpg')]);
    await settle();
    const first = controller.state.result?.points[2];
    if (first === undefined) throw new Error('no point');
    controller.pick(first);
    expect(controller.state.selectedCluster).toBe(1);
    expect(controller.membersOf(1)).toHaveLength(1);

    controller.setOptions({ timeWeight: 2, minClusters: 5, maxClusters: 3 });
    await controller.run();
    const options = getPhotoClusters.mock.calls.at(-1)?.[1];
    // The maximum never falls below the minimum.
    expect(options).toMatchObject({ timeWeight: 2, minClusters: 5, maxClusters: 5 });
    expect(controller.state.selectedCluster).toBeUndefined();
  });

  it('reports a failure and closes without a result', async () => {
    const { controller, getPhotoClusters } = setup();
    getPhotoClusters.mockRejectedValueOnce(new Error('worker down'));
    controller.start(FOLDER, [entry('a.jpg')]);
    await settle();
    expect(controller.state.phase).toBe('failed');
    expect(controller.state.error).toContain('worker down');
    controller.hide();
    expect(controller.state.visible).toBe(false);
  });
});

describe('creating folders from the groups', () => {
  it('makes one folder per group named from its tags and moves the photos in', async () => {
    ops.createDirectory.mockClear();
    ops.move.mockClear();
    const result = answer(0, 0, 1);
    const [first, second] = result.clusters;
    if (first === undefined || second === undefined) throw new Error('no clusters');
    const named: PhotoClusters = {
      ...result,
      clusters: [
        { ...first, topTags: ['beach', 'sea'] },
        { ...second, topTags: ['beach', 'sea'] },
      ],
    };
    const { controller } = setup(named);
    controller.start(FOLDER, [entry('a.jpg')]);
    await settle();
    await controller.createFolders();

    expect(ops.createDirectory.mock.calls.map((call) => call[1])).toEqual([
      'beach, sea',
      'beach, sea (2)',
    ]);
    expect(ops.move).toHaveBeenCalledTimes(2);
    expect(ops.move.mock.calls[0]?.[0]).toHaveLength(2);
    expect(ops.move.mock.calls[0]?.[1].uri).toBe('mock:///photos/Holiday/beach%2C%20sea');
    expect(controller.state.foldersPhase).toBe('applied');
    expect(controller.state.foldersDone).toBe(3);
  });

  it('reports a failure of the operations', async () => {
    ops.createDirectory.mockRejectedValueOnce(new Error('denied'));
    const { controller } = setup();
    controller.start(FOLDER, [entry('a.jpg')]);
    await settle();
    await controller.createFolders();
    expect(controller.state.foldersPhase).toBe('failed');
    expect(controller.state.foldersError).toContain('denied');
  });
});

describe('folder names', () => {
  const cluster = (index: number, topTags: string[]) => ({
    index,
    size: 1,
    representative: FOLDER,
    topTags,
  });

  it('de-duplicates names with a counter, ignoring case', () => {
    expect(uniqueFolderNames(['Beach', 'beach', 'Beach', 'Hike'])).toEqual([
      'Beach',
      'beach (2)',
      'Beach (3)',
      'Hike',
    ]);
  });

  it('uses the top tags, drops unsafe characters and falls back to the group number', () => {
    expect(clusterBaseName(cluster(0, ['a/b', 'sea', 'sun', 'sand']))).toBe('a b, sea, sun');
    expect(clusterBaseName(cluster(4, []))).toBe('Group 5');
    expect(clusterBaseName(cluster(1, ['  ', '?']))).toBe('Group 2');
  });
});

describe('normalisedOptions', () => {
  it('rounds the range, orders it and clamps weights', () => {
    expect(
      normalisedOptions({
        minClusters: 0.2,
        maxClusters: Number.NaN,
        imageWeight: -1,
        tagWeight: 99,
        timeWeight: Number.NaN,
        locationWeight: 9,
      }),
    ).toEqual({
      minClusters: 1,
      maxClusters: 1,
      imageWeight: 0,
      tagWeight: 4,
      timeWeight: 0,
      locationWeight: 4,
    });
  });
});
