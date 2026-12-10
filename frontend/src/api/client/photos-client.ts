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

/** What a photo job does beyond importing XMP and embedding images (task 0426). */
export interface PhotoJobOptions {
  /** Also describe photos that have no description with the vision model of the chat role. */
  readonly captions?: boolean;
}

/** Photo annotation: the job, its index and text-to-photo search (task 0425). */
export interface PhotosClient {
  /** Lists a folder without annotating, to say how many photos a run would take and how long. */
  estimatePhotoJob(
    root: Location,
    options?: PhotoJobOptions,
    signal?: AbortSignal,
  ): Promise<PhotoEstimate>;
  /** Starts annotating the photos under a consented folder; returns the job id. */
  startPhotoJob(root: Location, options?: PhotoJobOptions, signal?: AbortSignal): Promise<string>;
  getPhotoJob(jobId: string, signal?: AbortSignal): Promise<PhotoJobProgress>;
  getPhotoJobFailures(
    jobId: string,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoFailuresPage>;
  cancelPhotoJob(jobId: string, signal?: AbortSignal): Promise<void>;
  /** What the index holds for a photo, with per-field provenance; undefined when none. */
  getPhotoRecord(location: Location, signal?: AbortSignal): Promise<PhotoRecord | undefined>;
  /**
   * Takes reused captions off photos so a real caption is made for them by the next job with
   * captions (task 0433). Returns how many photos had a reused caption.
   */
  resetReusedPhotoCaptions(locations: readonly Location[], signal?: AbortSignal): Promise<number>;
  /** Forgets the photo data under a folder; returns how many photos were removed. */
  excludePhotoFolder(location: Location, signal?: AbortSignal): Promise<PhotoExclusionResult>;
  /** Sidecars below a folder whose photo is gone (task 0432). Cleaning up is a normal delete job. */
  getPhotoOrphans(
    root: Location,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoOrphansPage>;
  /** Finds photos by what they show. Rejects with a typed code when the capability is missing. */
  searchPhotos(query: string, limit?: number, signal?: AbortSignal): Promise<PhotoHit[]>;
}
