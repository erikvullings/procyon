import type {
  Location,
  PhotoEstimate,
  PhotoExclusionResult,
  PhotoFailuresPage,
  PhotoHit,
  PhotoJobProgress,
  PhotoOrphansPage,
  PhotoRecord,
} from '../../models';
import type { MockContext } from './mock-context';
import { MockClientError } from './mock-shared';
import type { PhotoJobOptions, PhotosClient } from './photos-client';

const MOCK_PHOTOS = 24;
const POLLS_TO_FINISH = 3;

interface MockPhotoJob {
  readonly root: Location;
  readonly captions: boolean;
  polls: number;
  cancelled: boolean;
}

/** In-memory photo annotation for `pnpm dev:mock`: a job that finishes after a few polls. */
export class MockPhotosClient implements PhotosClient {
  private readonly jobs = new Map<string, MockPhotoJob>();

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

  private job(jobId: string): MockPhotoJob {
    const job = this.jobs.get(jobId);
    if (job === undefined) throw new MockClientError('notFound', 'Unknown photo job');
    return job;
  }
}
