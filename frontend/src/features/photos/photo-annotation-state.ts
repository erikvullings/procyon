import type {
  Location,
  PhotoEstimate,
  PhotoFailure,
  PhotoJobProgress,
  PhotoUnavailableStage,
} from '../../models';

/** Where the annotation panel is: closed, sizing a folder, waiting for confirmation, or running. */
export type PhotoAnnotationPhase =
  | 'closed'
  | 'estimating'
  | 'confirm'
  | 'running'
  | 'finished'
  /** Listing orphaned sidecars (task 0432). */
  | 'orphans';

/** Complete state of the photo annotation panel (task 0425). */
export interface PhotoAnnotationState {
  readonly phase: PhotoAnnotationPhase;
  readonly root: Location | undefined;
  readonly estimate: PhotoEstimate | undefined;
  readonly jobId: string | undefined;
  readonly progress: PhotoJobProgress | undefined;
  readonly failures: readonly PhotoFailure[];
  readonly failuresTotal: number;
  readonly error: string | undefined;
  /** Cancel was pressed; the job stops after the photo in progress. */
  readonly cancelRequested: boolean;
  /** Sidecars whose photo is gone, below `root` (phase `orphans`). */
  readonly orphans: readonly Location[];
  readonly orphansTotal: number;
  /** Also describe photos without a description with the vision model (task 0426). */
  readonly captions: boolean;
  /**
   * Whether the annotation window is on screen. Closing it while a job runs only hides it: the
   * job keeps going and the operation centre card reopens it.
   */
  readonly visible: boolean;
}

export const INITIAL_PHOTO_ANNOTATION_STATE: PhotoAnnotationState = {
  phase: 'closed',
  root: undefined,
  estimate: undefined,
  jobId: undefined,
  progress: undefined,
  failures: [],
  failuresTotal: 0,
  error: undefined,
  cancelRequested: false,
  orphans: [],
  orphansTotal: 0,
  captions: false,
  visible: false,
};

/** The i18n key of the explanation for an unavailable stage's reason code. */
export function unavailableReasonKey(
  stage: PhotoUnavailableStage,
):
  | 'needsGemmaImageLibrary'
  | 'needsVisionModel'
  | 'remoteModelNeedsConsent'
  | 'facesUnavailable'
  | 'otherReason' {
  switch (stage.reason) {
    case 'needsGemmaImageLibrary':
    case 'needsVisionModel':
    case 'remoteModelNeedsConsent':
    case 'facesUnavailable':
      return stage.reason;
    default:
      return 'otherReason';
  }
}

/** `1h 05m`, `4m 10s` or `35s`; empty for unknown. */
export function formatDuration(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined) return '';
  const total = Math.max(0, Math.round(seconds));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const rest = total % 60;
  if (hours > 0) return `${hours}h ${String(minutes).padStart(2, '0')}m`;
  if (minutes > 0) return `${minutes}m ${String(rest).padStart(2, '0')}s`;
  return `${rest}s`;
}

/** Photos that arrived with annotations versus those Procyon described itself. */
export function importedAndGenerated(progress: PhotoJobProgress): {
  readonly imported: number;
  readonly generated: number;
} {
  const imported = Math.min(progress.xmpImported, progress.processed);
  return { imported, generated: Math.max(0, progress.processed - progress.failed - imported) };
}
