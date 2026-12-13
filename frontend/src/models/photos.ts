import type { PhotoBriefDto } from '../api/generated/models/photoBriefDto';
import type { PhotoClusterDto } from '../api/generated/models/photoClusterDto';
import type { PhotoClusterPointDto } from '../api/generated/models/photoClusterPointDto';
import type { PhotoClustersResponseDto } from '../api/generated/models/photoClustersResponseDto';
import type { PhotoDescriptionOriginDto } from '../api/generated/models/photoDescriptionOriginDto';
import type { PhotoEstimateDto } from '../api/generated/models/photoEstimateDto';
import type { PhotoExclusionResponseDto } from '../api/generated/models/photoExclusionResponseDto';
import type { PhotoFailureDto } from '../api/generated/models/photoFailureDto';
import type { PhotoFailuresPageDto } from '../api/generated/models/photoFailuresPageDto';
import type { PhotoGenerationMethodDto } from '../api/generated/models/photoGenerationMethodDto';
import type { PhotoGpsDto } from '../api/generated/models/photoGpsDto';
import type { PhotoJobProgressDto } from '../api/generated/models/photoJobProgressDto';
import type { PhotoOrphansPageDto } from '../api/generated/models/photoOrphansPageDto';
import type { PhotoRecordDto } from '../api/generated/models/photoRecordDto';
import type { PhotoSearchHitDto } from '../api/generated/models/photoSearchHitDto';
import type { PhotoSidecarNamingDto } from '../api/generated/models/photoSidecarNamingDto';
import type { PhotoSourceDto } from '../api/generated/models/photoSourceDto';
import type { PhotoSourcedTextDto } from '../api/generated/models/photoSourcedTextDto';
import type { PhotoSourceEntryDto } from '../api/generated/models/photoSourceEntryDto';
import type { PhotoSourceEvidenceDto } from '../api/generated/models/photoSourceEvidenceDto';
import type { PhotoSourceFilterDto } from '../api/generated/models/photoSourceFilterDto';
import type { PhotoSourcePageDto } from '../api/generated/models/photoSourcePageDto';
import type { PhotoSourceSelectionDto } from '../api/generated/models/photoSourceSelectionDto';
import type { PhotoTagOriginDto } from '../api/generated/models/photoTagOriginDto';
import type { PhotoUnavailableStageDto } from '../api/generated/models/photoUnavailableStageDto';
import type { PhotoWriteBackFieldDto } from '../api/generated/models/photoWriteBackFieldDto';
import type { PhotoWriteBackFieldKindDto } from '../api/generated/models/photoWriteBackFieldKindDto';
import type { PhotoWriteBackOptionsDto } from '../api/generated/models/photoWriteBackOptionsDto';
import type { PhotoWriteBackPhotoDto } from '../api/generated/models/photoWriteBackPhotoDto';
import type { PhotoWriteBackPreviewDto } from '../api/generated/models/photoWriteBackPreviewDto';
import type { PhotoWriteBackRefusalDto } from '../api/generated/models/photoWriteBackRefusalDto';
import type { PhotoWriteBackStatusDto } from '../api/generated/models/photoWriteBackStatusDto';
import type { PhotoWriteBackTargetDto } from '../api/generated/models/photoWriteBackTargetDto';
import type { PhotoWriteBackWarningDto } from '../api/generated/models/photoWriteBackWarningDto';
import type { Location } from './location';
import type { Operation } from './operation';

/** Photo annotation job and index types (task 0425). */
export type PhotoEstimate = PhotoEstimateDto;
export type PhotoJobProgress = PhotoJobProgressDto;
export type PhotoFailure = PhotoFailureDto;
export type PhotoFailuresPage = PhotoFailuresPageDto;
export type PhotoRecord = PhotoRecordDto;

/** The tags, caption and capture time the index holds for one photo, for grouping many. */
export type PhotoBrief = PhotoBriefDto;
/** Where a photo was taken (EXIF GPS), in degrees. */
export type PhotoGps = PhotoGpsDto;

/** How photos are grouped: the cluster range and how much each kind of evidence counts. */
export interface PhotoClusterOptions {
  readonly minClusters: number;
  readonly maxClusters: number;
  /** Weight of what the picture shows. */
  readonly imageWeight: number;
  /** Weight of the tags. */
  readonly tagWeight: number;
  /** Weight of the capture time (nearby dates are close). */
  readonly timeWeight: number;
  /** Weight of the GPS position (photos without GPS keep no position). */
  readonly locationWeight: number;
}
/** A group of related photos, with its representative and most common tags. */
export type PhotoCluster = PhotoClusterDto;
/** One photo on the 2D cluster map. */
export type PhotoClusterPoint = PhotoClusterPointDto;
/** The groups and map points of a clustering run. */
export type PhotoClusters = PhotoClustersResponseDto;
export type PhotoSourcedText = PhotoSourcedTextDto;
export type PhotoUnavailableStage = PhotoUnavailableStageDto;
export type PhotoExclusionResult = PhotoExclusionResponseDto;
/** A page of sidecars whose photo is gone (task 0432). Listed, never deleted automatically. */
export type PhotoOrphansPage = PhotoOrphansPageDto;

/** Where a photo came from (task 0431). */
export type PhotoSource = PhotoSourceDto;
/** A rule that decided a photo's source; weak rules count only together. */
export type PhotoSourceEvidence = PhotoSourceEvidenceDto;
/** A classified photo with its evidence, size and "this is mine" state. */
export type PhotoSourceEntry = PhotoSourceEntryDto;
/** A page of photos by source, with count and total size of everything that matched. */
export type PhotoSourcePage = PhotoSourcePageDto;
/** Every photo a source filter matched (bounded), to feed the normal delete operation. */
export type PhotoSourceSelection = PhotoSourceSelectionDto;

/** What a source query matches (task 0431). */
export interface PhotoSourceFilter {
  /** Only these sources; empty or absent means every source. */
  readonly sources?: readonly PhotoSource[];
  /** Only photos in this folder. */
  readonly folder?: Location;
  /** With a folder: include its subfolders. */
  readonly recursive?: boolean;
  /** Only photos at or after this time (ms since the epoch). */
  readonly fromMs?: number;
  /** Only photos before this time (ms since the epoch). */
  readonly toMs?: number;
  /** Include photos marked "this is mine" (left out by default). */
  readonly includeMine?: boolean;
}

/** The wire body of a source filter: absent fields stay absent, arrays are plain copies. */
export function sourceFilterBody(filter: PhotoSourceFilter): PhotoSourceFilterDto {
  return {
    sources: [...(filter.sources ?? [])],
    ...(filter.folder ? { folder: filter.folder } : {}),
    recursive: filter.recursive ?? false,
    ...(filter.fromMs !== undefined ? { fromMs: filter.fromMs } : {}),
    ...(filter.toMs !== undefined ? { toMs: filter.toMs } : {}),
    includeMine: filter.includeMine ?? false,
  };
}

/** How a generated tag or description was produced (task 0433). */
export type PhotoGenerationMethod = PhotoGenerationMethodDto;
/** Method and score of a zero-shot tag. */
export type PhotoTagOrigin = PhotoTagOriginDto;
/** Where a generated description came from; `reused` carries the source photo. */
export type PhotoDescriptionOrigin = PhotoDescriptionOriginDto;

/** Where a photo field came from: imported from XMP, or generated by Procyon. */
export type PhotoFieldSource = PhotoSourcedText['source'];

/**
 * A photo found by a text query. A distinct member of the result union, never mixed into
 * document evidence: ranking photos against documents is not defined (rank fusion is out of
 * scope for task 0425).
 */
export interface PhotoHit {
  readonly kind: 'photo';
  readonly location: Location;
  readonly score: number;
}

/** What a search can return: document evidence or photos. */
export type SearchHit = { readonly kind: 'document'; readonly evidenceId: string } | PhotoHit;

export function photoHitFromDto(dto: PhotoSearchHitDto): PhotoHit {
  return { kind: 'photo', location: dto.location, score: dto.score };
}

/** Opt-in write-back of annotations to sidecars or files (task 0428). */
export type PhotoWriteBackOptions = PhotoWriteBackOptionsDto;
export type PhotoWriteBackTarget = PhotoWriteBackTargetDto;
export type PhotoSidecarNaming = PhotoSidecarNamingDto;
export type PhotoWriteBackField = PhotoWriteBackFieldDto;
export type PhotoWriteBackFieldKind = PhotoWriteBackFieldKindDto;
export type PhotoWriteBackPhoto = PhotoWriteBackPhotoDto;
export type PhotoWriteBackPreview = PhotoWriteBackPreviewDto;
export type PhotoWriteBackStatus = PhotoWriteBackStatusDto;
export type PhotoWriteBackRefusal = PhotoWriteBackRefusalDto;
export type PhotoWriteBackWarning = PhotoWriteBackWarningDto;

/**
 * A started write-back: a normal operation of kind `writeBackPhotoAnnotations` (progress, cancel
 * and undo use the operations API), and the photos left out of it with the reason. No `operation`
 * when no photo had anything to write.
 */
export interface StartPhotoWriteBackResult {
  readonly operation?: Operation;
  readonly leftOut: readonly PhotoWriteBackPhoto[];
}
