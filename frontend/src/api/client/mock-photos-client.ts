import type {
  EnableFacesRequest,
  FaceCluster,
  FaceClusterPage,
  FaceDetail,
  FacePack,
  FacePackInfo,
  FacesComponentStatus,
  Location,
  PhotoBrief,
  PhotoClusterOptions,
  PhotoClusters,
  PhotoEstimate,
  PhotoExclusionResult,
  PhotoFailuresPage,
  PhotoHit,
  PhotoJobProgress,
  PhotoOrphansPage,
  PhotoRecord,
  PhotoSource,
  PhotoSourceEntry,
  PhotoSourceFilter,
  PhotoSourcePage,
  PhotoSourceSelection,
  PhotoWriteBackOptions,
  PhotoWriteBackPhoto,
  PhotoWriteBackPreview,
  RejectFacesResult,
  RemoveFacesResult,
  StartPhotoWriteBackResult,
} from '../../models';
import type { MockContext } from './mock-context';
import { MockClientError } from './mock-shared';
import type { PhotoJobOptions, PhotosClient } from './photos-client';

const MOCK_PHOTOS = 24;
const POLLS_TO_FINISH = 3;

const MOCK_SOURCES: readonly PhotoSource[] = [
  'messaging',
  'camera',
  'screenshot',
  'messaging',
  'unknown',
  'editedExported',
];
const MOCK_DAY_MS = 86_400_000;
const MOCK_NEWEST_MS = Date.UTC(2023, 4, 4);

function mockSourceEntries(folder: Location): PhotoSourceEntry[] {
  const base = folder.uri.replace(/\/$/, '');
  return Array.from({ length: MOCK_PHOTOS }, (_, index) => {
    const source = MOCK_SOURCES[index % MOCK_SOURCES.length] ?? 'unknown';
    return {
      location: { providerId: folder.providerId, uri: `${base}/mock-${index}.jpg` },
      source,
      evidence:
        source === 'unknown' ? [] : [{ rule: `mock-${source}-rule`, strong: index % 2 === 0 }],
      ruleVersion: 1,
      sizeBytes: 100_000 + index * 1000,
      timeMs: MOCK_NEWEST_MS - index * MOCK_DAY_MS,
      mine: false,
    };
  });
}

interface MockPhotoJob {
  readonly root: Location;
  readonly captions: boolean;
  polls: number;
  cancelled: boolean;
}

/** What the mock says a write-back would do: a caption into the chosen target, never RAW embedded. */
function mockWriteBackPhoto(photo: Location, options: PhotoWriteBackOptions): PhotoWriteBackPhoto {
  const sidecar = { providerId: photo.providerId, uri: `${photo.uri}.xmp` };
  if (options.target === 'embedded' && /\.(cr2|cr3|nef|arw|dng|raf|orf|rw2)$/i.test(photo.uri)) {
    return {
      photo,
      targetExists: false,
      status: 'refused',
      refusal: 'rawNotEmbeddable',
      fields: [],
      keptFields: [],
      alreadyWritten: [],
      warnings: [],
    };
  }
  return {
    photo,
    targetLocation: options.target === 'sidecar' ? sidecar : photo,
    targetExists: false,
    status: 'ready',
    fields: [
      { field: 'description', value: 'A mock caption', method: 'model' },
      ...(options.includeGeneratedTags ? [{ field: 'tag' as const, value: 'mock' }] : []),
    ],
    keptFields: [],
    alreadyWritten: [],
    warnings: options.target === 'embedded' ? ['cloudReupload'] : [],
  };
}

function mockPack(id: FacePack, licensed: boolean): FacePackInfo {
  return {
    id,
    label: licensed ? 'Higher accuracy (buffalo_l)' : 'Default (YuNet + AuraFace)',
    requiresLicenceAcceptance: licensed,
    installable: true,
    files: [],
  };
}

function mockClusters(): FaceCluster[] {
  return [
    {
      id: 1,
      name: null,
      suggestedName: 'Anna',
      faceCount: 5,
      photoCount: 5,
      sampleFaceIds: ['mock-1-f0', 'mock-2-f0'],
    },
    {
      id: 2,
      name: null,
      suggestedName: null,
      faceCount: 2,
      photoCount: 2,
      sampleFaceIds: ['mock-3-f0'],
    },
  ];
}

/** In-memory photo annotation for `pnpm dev:mock`: a job that finishes after a few polls. */
export class MockPhotosClient implements PhotosClient {
  private readonly jobs = new Map<string, MockPhotoJob>();
  private facesEnabled: FacePack | undefined;
  private facesInstalled: FacePack | undefined;
  private clusters: FaceCluster[] = mockClusters();

  constructor(private readonly ctx: MockContext) {}

  estimatePhotoJob(
    _root: Location,
    options?: PhotoJobOptions,
    signal?: AbortSignal,
  ): Promise<PhotoEstimate> {
    const captions = options?.captions === true;
    return this.ctx.perform('estimatePhotoJob', signal, () => ({
      photos: MOCK_PHOTOS,
      pending: MOCK_PHOTOS,
      alreadyDone: 0,
      folders: 2,
      truncated: false,
      basis: 'sample' as const,
      photosPerHour: 1800,
      estimatedSeconds: Math.round((MOCK_PHOTOS / 1800) * 3600),
      unavailableStages: [
        { stage: 'embedding', reason: 'needsGemmaImageLibrary' as const, detail: null },
        ...(captions
          ? [{ stage: 'caption', reason: 'needsVisionModel' as const, detail: null }]
          : []),
      ],
    }));
  }

  startPhotoJob(root: Location, options?: PhotoJobOptions, signal?: AbortSignal): Promise<string> {
    const captions = options?.captions === true;
    return this.ctx.perform('startPhotoJob', signal, () => {
      const jobId = `mock-photo-job-${this.ctx.seed}-${this.jobs.size + 1}`;
      this.jobs.set(jobId, { root, captions, polls: 0, cancelled: false });
      return jobId;
    });
  }

  getPhotoJob(jobId: string, signal?: AbortSignal): Promise<PhotoJobProgress> {
    return this.ctx.perform('getPhotoJob', signal, () => {
      const job = this.job(jobId);
      job.polls += 1;
      const done = job.cancelled || job.polls >= POLLS_TO_FINISH;
      const processed = done && !job.cancelled ? MOCK_PHOTOS : Math.floor(MOCK_PHOTOS / 3);
      return {
        jobId,
        status: job.cancelled ? 'cancelled' : done ? 'completed' : 'running',
        discovered: MOCK_PHOTOS,
        processed,
        failed: processed > 0 ? 1 : 0,
        skippedUnchanged: 0,
        skippedFolders: 0,
        removed: 0,
        xmpImported: Math.floor(processed / 2),
        photosPerHour: 1800,
        estimatedRemainingSeconds: done ? 0 : 40,
        stageRuns: [{ stage: 'xmp', runs: processed }],
        stageTimings: [
          { stage: 'xmp', runs: processed, totalMillis: processed * 12, meanMillis: 12 },
        ],
        unavailableStages: [
          { stage: 'embedding', reason: 'needsGemmaImageLibrary' as const, detail: null },
          ...(job.captions
            ? [{ stage: 'caption', reason: 'needsVisionModel' as const, detail: null }]
            : []),
        ],
        captionsPending: job.captions && !done ? MOCK_PHOTOS - processed : 0,
        captionsTotal: job.captions ? MOCK_PHOTOS : 0,
      };
    });
  }

  getPhotoJobFailures(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoFailuresPage> {
    return this.ctx.perform('getPhotoJobFailures', signal, () => {
      const job = this.job(jobId);
      const base = job.root.uri.replace(/\/$/, '');
      const all = [
        {
          location: { providerId: job.root.providerId, uri: `${base}/broken.jpg` },
          stage: 'xmp',
          message: 'The XMP packet is not valid XML.',
        },
      ];
      const offset = options?.offset ?? 0;
      const limit = options?.limit ?? 100;
      return {
        jobId,
        offset,
        limit,
        total: all.length,
        hasMore: offset + limit < all.length,
        failures: all.slice(offset, offset + limit),
      };
    });
  }

  cancelPhotoJob(jobId: string, signal?: AbortSignal): Promise<void> {
    return this.ctx.perform('cancelPhotoJob', signal, () => {
      this.job(jobId).cancelled = true;
    });
  }

  getPhotoBriefs(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<readonly PhotoBrief[]> {
    return this.ctx.perform('getPhotoBriefs', signal, () =>
      locations.map((location) => ({
        location,
        tags: ['beach', 'sunset'],
        caption: 'Two people on a beach at sunset.',
        takenAtMs: Date.UTC(2024, 6, 1),
        gps: { latitude: 52.37, longitude: 4.9 },
      })),
    );
  }

  getPhotoClusters(
    locations: readonly Location[],
    options: PhotoClusterOptions,
    signal?: AbortSignal,
  ): Promise<PhotoClusters> {
    return this.ctx.perform('getPhotoClusters', signal, () => {
      // Deterministic: photos dealt round-robin into clusters laid out on a ring, each photo
      // jittered around its cluster centre.
      const count = Math.max(
        1,
        Math.min(options.maxClusters, Math.max(options.minClusters, 3), locations.length),
      );
      const centre = (cluster: number): { x: number; y: number } => ({
        x: 0.6 * Math.cos((2 * Math.PI * cluster) / count),
        y: 0.6 * Math.sin((2 * Math.PI * cluster) / count),
      });
      const points = locations.map((location, index) => {
        const cluster = index % count;
        const { x, y } = centre(cluster);
        return {
          location,
          cluster,
          x: x + 0.25 * Math.cos(index * 2.4),
          y: y + 0.25 * Math.sin(index * 2.4),
        };
      });
      const clusters = Array.from({ length: count }, (_, index) => {
        const members = points.filter((point) => point.cluster === index);
        return {
          index,
          size: members.length,
          representative: (members[0] ?? points[0])?.location ?? { providerId: 'mock', uri: '' },
          topTags: index % 2 === 0 ? ['beach', 'sunset'] : ['dog', 'park'],
        };
      });
      return { clusters, points, skipped: 0 };
    });
  }

  getPhotoRecord(location: Location, signal?: AbortSignal): Promise<PhotoRecord | undefined> {
    return this.ctx.perform('getPhotoRecord', signal, () => ({
      location,
      description: { value: 'Two people on a beach at sunset.', source: 'generated' as const },
      tags: [
        { value: 'beach', source: 'xmp' as const },
        { value: 'sunset', source: 'generated' as const },
        { value: 'dog', source: 'generated' as const },
      ],
      tagOrigins: [{ tag: 'dog', method: 'zeroShot' as const, score: 0.41 }],
      hierarchicalTags: [],
      persons: [{ value: 'Alex', source: 'xmp' as const }],
      faces: [],
    }));
  }

  resetReusedPhotoCaptions(locations: readonly Location[], signal?: AbortSignal): Promise<number> {
    return this.ctx.perform('resetReusedPhotoCaptions', signal, () => locations.length);
  }

  /** The mock's "this is mine" marks, by location uri. */
  private readonly mine = new Set<string>();

  private matchingSources(filter: PhotoSourceFilter): PhotoSourceEntry[] {
    const folder = filter.folder ?? { providerId: 'local', uri: 'file:///mock/photos' };
    return mockSourceEntries(folder)
      .map((entry) => ({ ...entry, mine: this.mine.has(entry.location.uri) }))
      .filter(
        (entry) =>
          (!filter.sources?.length || filter.sources.includes(entry.source)) &&
          (filter.includeMine || !entry.mine) &&
          (filter.fromMs === undefined || (entry.timeMs ?? 0) >= filter.fromMs) &&
          (filter.toMs === undefined || (entry.timeMs ?? 0) < filter.toMs),
      );
  }

  listPhotosBySource(
    filter: PhotoSourceFilter,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoSourcePage> {
    return this.ctx.perform('listPhotosBySource', signal, () => {
      const matches = this.matchingSources(filter);
      const offset = options?.offset ?? 0;
      const entries = matches.slice(offset, offset + (options?.limit ?? 100));
      return {
        entries,
        totalCount: matches.length,
        totalSizeBytes: matches.reduce((sum, entry) => sum + (entry.sizeBytes ?? 0), 0),
        offset,
        hasMore: offset + entries.length < matches.length,
      };
    });
  }

  selectPhotosBySource(
    filter: PhotoSourceFilter,
    signal?: AbortSignal,
  ): Promise<PhotoSourceSelection> {
    return this.ctx.perform('selectPhotosBySource', signal, () => {
      const matches = this.matchingSources(filter);
      return {
        locations: matches.map((entry) => entry.location),
        totalCount: matches.length,
        totalSizeBytes: matches.reduce((sum, entry) => sum + (entry.sizeBytes ?? 0), 0),
        truncated: false,
      };
    });
  }

  markPhotosMine(
    locations: readonly Location[],
    mine: boolean,
    signal?: AbortSignal,
  ): Promise<number> {
    return this.ctx.perform('markPhotosMine', signal, () => {
      let changed = 0;
      for (const location of locations) {
        if (mine !== this.mine.has(location.uri)) {
          changed += 1;
        }
        if (mine) {
          this.mine.add(location.uri);
        } else {
          this.mine.delete(location.uri);
        }
      }
      return changed;
    });
  }

  getPhotoOrphans(
    root: Location,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoOrphansPage> {
    return this.ctx.perform('getPhotoOrphans', signal, () => {
      const base = root.uri.replace(/\/$/, '');
      const all = ['gone-1.jpg.xmp', 'gone-2.jpg.xmp'].map((name) => ({
        providerId: root.providerId,
        uri: `${base}/${name}`,
      }));
      const offset = options?.offset ?? 0;
      return { total: all.length, orphans: all.slice(offset, offset + (options?.limit ?? 100)) };
    });
  }

  previewPhotoWriteBack(
    photos: readonly Location[],
    options: PhotoWriteBackOptions,
    signal?: AbortSignal,
  ): Promise<PhotoWriteBackPreview> {
    return this.ctx.perform('previewPhotoWriteBack', signal, () => ({
      photos: photos.map((photo) => mockWriteBackPhoto(photo, options)),
    }));
  }

  async startPhotoWriteBack(
    photos: readonly Location[],
    options: PhotoWriteBackOptions,
    signal?: AbortSignal,
  ): Promise<StartPhotoWriteBackResult> {
    const preview = await this.previewPhotoWriteBack(photos, options, signal);
    const ready = preview.photos.filter((photo) => photo.status === 'ready');
    const leftOut = preview.photos.filter((photo) => photo.status !== 'ready');
    if (ready.length === 0) {
      return { leftOut };
    }
    const operation = await this.ctx.operationClient.startOperation(
      {
        type: 'writeBackPhotoAnnotations',
        sources: ready.map((photo) => photo.photo),
        conflictPolicy: 'ask',
      },
      signal,
    );
    return { operation, leftOut };
  }

  excludePhotoFolder(_location: Location, signal?: AbortSignal): Promise<PhotoExclusionResult> {
    return this.ctx.perform('excludePhotoFolder', signal, () => ({ removed: MOCK_PHOTOS }));
  }

  searchPhotos(query: string, _limit?: number, signal?: AbortSignal): Promise<PhotoHit[]> {
    return this.ctx.perform('searchPhotos', signal, () => {
      if (query.trim().length === 0) {
        throw new MockClientError('invalidRequest', 'A photo search needs a query', {
          reason: 'semanticQueryEmpty',
        });
      }
      return [1, 2, 3].map((index) => ({
        kind: 'photo' as const,
        location: { providerId: 'mock', uri: `mock:///photos/mock-${index}.jpg` },
        score: 1 - index / 10,
      }));
    });
  }

  getFacesComponent(signal?: AbortSignal): Promise<FacesComponentStatus> {
    return this.ctx.perform('getFacesComponent', signal, () => this.facesStatus());
  }

  enableFaces(request: EnableFacesRequest, signal?: AbortSignal): Promise<FacesComponentStatus> {
    return this.ctx.perform('enableFaces', signal, () => {
      if (request.pack === 'higherAccuracy' && request.acceptLicence !== true) {
        throw new MockClientError('invalidRequest', 'The licence of this pack must be accepted');
      }
      this.facesEnabled = request.pack;
      return this.facesStatus();
    });
  }

  installFaces(signal?: AbortSignal): Promise<FacesComponentStatus> {
    return this.ctx.perform('installFaces', signal, () => {
      if (this.facesEnabled === undefined) {
        throw new MockClientError('invalidRequest', 'Turn faces on first');
      }
      this.facesInstalled = this.facesEnabled;
      return this.facesStatus();
    });
  }

  removeFacesComponent(signal?: AbortSignal): Promise<RemoveFacesResult> {
    return this.ctx.perform('removeFacesComponent', signal, () => {
      this.facesEnabled = undefined;
      this.facesInstalled = undefined;
      this.clusters = mockClusters();
      return { workerDataErased: true };
    });
  }

  listFaceClusters(
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<FaceClusterPage> {
    return this.ctx.perform('listFaceClusters', signal, () => {
      const offset = options?.offset ?? 0;
      const sorted = [...this.clusters].sort((a, b) => b.faceCount - a.faceCount || a.id - b.id);
      return {
        total: sorted.length,
        clusters: sorted.slice(offset, offset + (options?.limit ?? 50)),
      };
    });
  }

  nameFaceCluster(
    clusterId: number,
    name: string | undefined,
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('nameFaceCluster', signal, () => {
      const cluster = this.cluster(clusterId);
      const trimmed = name?.trim();
      this.replaceCluster({
        ...cluster,
        ...(trimmed === undefined || trimmed === '' ? { name: null } : { name: trimmed }),
      });
    });
  }

  mergeFaceClusters(
    targetId: number,
    sourceIds: readonly number[],
    signal?: AbortSignal,
  ): Promise<void> {
    return this.ctx.perform('mergeFaceClusters', signal, () => {
      const target = this.cluster(targetId);
      const sources = [...new Set(sourceIds)]
        .filter((id) => id !== targetId)
        .map((id) => this.cluster(id));
      this.clusters = this.clusters.filter((c) => !sources.some((s) => s.id === c.id));
      this.replaceCluster({
        ...target,
        faceCount: target.faceCount + sources.reduce((sum, c) => sum + c.faceCount, 0),
        photoCount: target.photoCount + sources.reduce((sum, c) => sum + c.photoCount, 0),
        sampleFaceIds: [...target.sampleFaceIds, ...sources.flatMap((c) => c.sampleFaceIds)].slice(
          0,
          6,
        ),
      });
    });
  }

  splitFaceCluster(
    clusterId: number,
    faceIds: readonly string[],
    signal?: AbortSignal,
  ): Promise<number> {
    return this.ctx.perform('splitFaceCluster', signal, () => {
      const cluster = this.cluster(clusterId);
      if (faceIds.length === 0 || faceIds.length >= cluster.faceCount) {
        throw new MockClientError('invalidRequest', 'Split some, but not all, faces of a cluster');
      }
      const id = Math.max(0, ...this.clusters.map((c) => c.id)) + 1;
      this.replaceCluster({ ...cluster, faceCount: cluster.faceCount - faceIds.length });
      this.clusters.push({
        id,
        name: null,
        suggestedName: null,
        faceCount: faceIds.length,
        photoCount: faceIds.length,
        sampleFaceIds: [...faceIds].slice(0, 6),
      });
      return id;
    });
  }

  rejectFaces(
    target: { faceIds?: readonly string[]; clusterId?: number },
    signal?: AbortSignal,
  ): Promise<RejectFacesResult> {
    return this.ctx.perform('rejectFaces', signal, () => {
      if (target.clusterId !== undefined) {
        const cluster = this.cluster(target.clusterId);
        this.clusters = this.clusters.filter((c) => c.id !== cluster.id);
        return { rejected: cluster.faceCount };
      }
      return { rejected: target.faceIds?.length ?? 0 };
    });
  }

  getFaceDetail(faceId: string, signal?: AbortSignal): Promise<FaceDetail> {
    return this.ctx.perform('getFaceDetail', signal, () => ({
      faceId,
      location: { providerId: 'mock', uri: 'mock:///photos/mock-1.jpg' },
      clusterId: this.clusters[0]?.id ?? null,
      x: 0.3,
      y: 0.2,
      width: 0.2,
      height: 0.3,
      xmpName: null,
    }));
  }

  getFaceCrop(
    _faceId: string,
    _edge?: number,
    signal?: AbortSignal,
  ): Promise<Uint8Array | undefined> {
    return this.ctx.perform('getFaceCrop', signal, () => undefined);
  }

  searchPhotosOfPerson(query: string, limit?: number, signal?: AbortSignal): Promise<PhotoHit[]> {
    return this.ctx.perform('searchPhotosOfPerson', signal, () => {
      const wanted = query.trim().toLowerCase();
      if (wanted === '') {
        throw new MockClientError('invalidRequest', 'A people search needs a name');
      }
      const named = this.clusters.some((c) => c.name?.toLowerCase().includes(wanted) === true);
      return named
        ? [1, 2].slice(0, limit ?? 2).map((index) => ({
            kind: 'photo' as const,
            location: { providerId: 'mock', uri: `mock:///photos/mock-${index}.jpg` },
            score: 1,
          }))
        : [];
    });
  }

  private facesStatus(): FacesComponentStatus {
    return {
      packs: [mockPack('default', false), mockPack('higherAccuracy', true)],
      ...(this.facesEnabled === undefined ? {} : { enabled: this.facesEnabled }),
      ...(this.facesInstalled === undefined ? {} : { installed: this.facesInstalled }),
      removalPending: false,
      workerReady: this.facesInstalled !== undefined,
      licenceAcceptances: [],
      clusterCount: this.facesInstalled === undefined ? 0 : this.clusters.length,
    };
  }

  private cluster(id: number): FaceCluster {
    const found = this.clusters.find((c) => c.id === id);
    if (found === undefined) throw new MockClientError('notFound', 'Unknown face cluster');
    return found;
  }

  private replaceCluster(next: FaceCluster): void {
    this.clusters = this.clusters.map((c) => (c.id === next.id ? next : c));
  }

  private job(jobId: string): MockPhotoJob {
    const job = this.jobs.get(jobId);
    if (job === undefined) throw new MockClientError('notFound', 'Unknown photo job');
    return job;
  }
}
