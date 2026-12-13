import type {
  EnableFacesRequest,
  FaceClusterPage,
  FaceDetail,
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
  PhotoSourceFilter,
  PhotoSourcePage,
  PhotoSourceSelection,
  PhotoWriteBackOptions,
  PhotoWriteBackPreview,
  RejectFacesResult,
  RemoveFacesResult,
  StartPhotoWriteBackResult,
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
  /** Tags, caption and capture time of many photos from the index only; unindexed photos are left out. */
  getPhotoBriefs(
    locations: readonly Location[],
    signal?: AbortSignal,
  ): Promise<readonly PhotoBrief[]>;
  /**
   * Groups indexed photos by what they show, their tags and their capture time, with a 2D map
   * position per photo. Photos without an index entry or image vector are counted as skipped.
   */
  getPhotoClusters(
    locations: readonly Location[],
    options: PhotoClusterOptions,
    signal?: AbortSignal,
  ): Promise<PhotoClusters>;
  /**
   * Takes reused captions off photos so a real caption is made for them by the next job with
   * captions (task 0433). Returns how many photos had a reused caption.
   */
  resetReusedPhotoCaptions(locations: readonly Location[], signal?: AbortSignal): Promise<number>;
  /**
   * Photos by where they came from (camera, screenshot, messaging, ...), newest first, with the
   * count and total size of everything that matched (task 0431). Deleting them is the normal
   * delete operation on the returned locations.
   */
  listPhotosBySource(
    filter: PhotoSourceFilter,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoSourcePage>;
  /** Every photo a filter matches (bounded), for "select all messaging photos in this folder". */
  selectPhotosBySource(
    filter: PhotoSourceFilter,
    signal?: AbortSignal,
  ): Promise<PhotoSourceSelection>;
  /**
   * Marks photos "this is mine" (a false positive of their source: excluded from that source from
   * then on) or takes the mark off. Returns how many photos changed.
   */
  markPhotosMine(
    locations: readonly Location[],
    mine: boolean,
    signal?: AbortSignal,
  ): Promise<number>;
  /** Forgets the photo data under a folder; returns how many photos were removed. */
  excludePhotoFolder(location: Location, signal?: AbortSignal): Promise<PhotoExclusionResult>;
  /** Sidecars below a folder whose photo is gone (task 0432). Cleaning up is a normal delete job. */
  getPhotoOrphans(
    root: Location,
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<PhotoOrphansPage>;
  /**
   * What writing the index's annotations back would add, per selected photo and target, without
   * writing (task 0428). Always an explicit selection; never a folder.
   */
  previewPhotoWriteBack(
    photos: readonly Location[],
    options: PhotoWriteBackOptions,
    signal?: AbortSignal,
  ): Promise<PhotoWriteBackPreview>;
  /**
   * Writes back the selected photos as an operation (merge only: existing values are never
   * overwritten). Progress, cancellation and undo go through the operations API.
   */
  startPhotoWriteBack(
    photos: readonly Location[],
    options: PhotoWriteBackOptions,
    signal?: AbortSignal,
  ): Promise<StartPhotoWriteBackResult>;
  /** Finds photos by what they show. Rejects with a typed code when the capability is missing. */
  searchPhotos(query: string, limit?: number, signal?: AbortSignal): Promise<PhotoHit[]>;

  /** The optional faces component: what is on, installed and ready (task 0427). */
  getFacesComponent(signal?: AbortSignal): Promise<FacesComponentStatus>;
  /** Turns a pack on; a licensed pack needs `acceptLicence`. Downloading is `installFaces`. */
  enableFaces(request: EnableFacesRequest, signal?: AbortSignal): Promise<FacesComponentStatus>;
  /** Downloads and verifies the models of the enabled pack. */
  installFaces(signal?: AbortSignal): Promise<FacesComponentStatus>;
  /** Removes the component and erases every face row, name and vector. */
  removeFacesComponent(signal?: AbortSignal): Promise<RemoveFacesResult>;
  /** Face clusters, largest first. */
  listFaceClusters(
    options?: { offset?: number; limit?: number },
    signal?: AbortSignal,
  ): Promise<FaceClusterPage>;
  /** Names a cluster, or clears its name with `undefined`. */
  nameFaceCluster(clusterId: number, name: string | undefined, signal?: AbortSignal): Promise<void>;
  /** Merges `sourceIds` into `targetId`. */
  mergeFaceClusters(
    targetId: number,
    sourceIds: readonly number[],
    signal?: AbortSignal,
  ): Promise<void>;
  /** Moves faces out of a cluster into a new one; returns the new cluster id. */
  splitFaceCluster(
    clusterId: number,
    faceIds: readonly string[],
    signal?: AbortSignal,
  ): Promise<number>;
  /** Marks faces ("not a face") or a whole cluster as rejected; returns how many faces. */
  rejectFaces(
    target: { faceIds?: readonly string[]; clusterId?: number },
    signal?: AbortSignal,
  ): Promise<RejectFacesResult>;
  /** Where a face is: its photo, box and cluster. */
  getFaceDetail(faceId: string, signal?: AbortSignal): Promise<FaceDetail>;
  /** A bounded JPEG of one face; undefined when unavailable. */
  getFaceCrop(faceId: string, edge?: number, signal?: AbortSignal): Promise<Uint8Array | undefined>;
  /** Photos with the person a query names ("photos with Anna"). */
  searchPhotosOfPerson(query: string, limit?: number, signal?: AbortSignal): Promise<PhotoHit[]>;
}
