import type {
  Location,
  PhotoSidecarNaming,
  PhotoWriteBackOptions,
  PhotoWriteBackPhoto,
  PhotoWriteBackPreview,
  PhotoWriteBackRefusal,
  PhotoWriteBackTarget,
  PhotoWriteBackWarning,
} from '../../models';

/** "Write annotations to files…" (task 0428): `open` while choosing, `started` once handed off. */
export type PhotoWriteBackPhase = 'closed' | 'open' | 'starting' | 'started';

/** Every option the dialog sets, with no gaps; assignable to the API's options. */
export interface PhotoWriteBackFormOptions extends PhotoWriteBackOptions {
  readonly target: PhotoWriteBackTarget;
  readonly sidecarNaming: PhotoSidecarNaming;
  readonly includeGeneratedTags: boolean;
  readonly minTagScore: number;
  readonly keepBackup: boolean;
  readonly acceptEmbeddedWarning: boolean;
}

export interface PhotoWriteBackState {
  readonly phase: PhotoWriteBackPhase;
  /** The explicit selection; never a folder. */
  readonly photos: readonly Location[];
  readonly options: PhotoWriteBackFormOptions;
  readonly preview: PhotoWriteBackPreview | undefined;
  readonly previewing: boolean;
  /** Photos the started write-back left out, with the reason (phase `started`). */
  readonly leftOut: readonly PhotoWriteBackPhoto[];
  /** Photos the started operation writes (phase `started`). */
  readonly started: number;
  readonly error: string | undefined;
}

export const DEFAULT_WRITE_BACK_OPTIONS: PhotoWriteBackFormOptions = {
  target: 'sidecar',
  sidecarNaming: 'photoNameXmp',
  includeGeneratedTags: false,
  minTagScore: 0.5,
  keepBackup: true,
  acceptEmbeddedWarning: false,
};

export const INITIAL_PHOTO_WRITE_BACK_STATE: PhotoWriteBackState = {
  phase: 'closed',
  photos: [],
  options: DEFAULT_WRITE_BACK_OPTIONS,
  preview: undefined,
  previewing: false,
  leftOut: [],
  started: 0,
  error: undefined,
};

export interface PhotoWriteBackSummary {
  readonly ready: number;
  readonly nothingToWrite: number;
  readonly refused: number;
  /** Values that would be added across all ready photos. */
  readonly fields: number;
}

export function summarizeWriteBack(preview: PhotoWriteBackPreview): PhotoWriteBackSummary {
  let ready = 0;
  let nothingToWrite = 0;
  let refused = 0;
  let fields = 0;
  for (const photo of preview.photos) {
    if (photo.status === 'ready') {
      ready += 1;
      fields += photo.fields.length;
    } else if (photo.status === 'nothingToWrite') nothingToWrite += 1;
    else refused += 1;
  }
  return { ready, nothingToWrite, refused, fields };
}

/** Embedded writes to a cloud drive re-upload the whole photo; the person must accept that. */
export function needsEmbeddedAcknowledgement(preview: PhotoWriteBackPreview | undefined): boolean {
  return (
    preview?.photos.some(
      (photo) =>
        photo.warnings.includes('cloudReupload') || photo.refusal === 'embeddedWarningNotAccepted',
    ) ?? false
  );
}

/** Whether Start is allowed: something is ready, and a needed acknowledgement was given. */
export function canStartWriteBack(state: PhotoWriteBackState): boolean {
  if (state.phase !== 'open' || state.previewing || state.preview === undefined) return false;
  if (summarizeWriteBack(state.preview).ready === 0) return false;
  return !(
    state.options.target === 'embedded' &&
    needsEmbeddedAcknowledgement(state.preview) &&
    !state.options.acceptEmbeddedWarning
  );
}

export type WriteBackRefusalKey = `refusal_${PhotoWriteBackRefusal}`;
export type WriteBackWarningKey = `warning_${PhotoWriteBackWarning}`;

export function refusalKey(refusal: PhotoWriteBackRefusal | null | undefined): WriteBackRefusalKey {
  return `refusal_${refusal ?? 'notWritable'}`;
}

export function warningKey(warning: PhotoWriteBackWarning): WriteBackWarningKey {
  return `warning_${warning}`;
}
