import type { OperationId } from './ids';
import type { EntryRef, Location } from './location';

/** Initial operation kinds (spec §17). */
export type OperationKind =
  | 'createArchive'
  | 'moveToArchive'
  | 'createDirectory'
  | 'createFile'
  | 'createLink'
  | 'rename'
  | 'copy'
  | 'move'
  | 'duplicate'
  | 'trash'
  | 'delete'
  | 'undo'
  | 'editImageMetadata'
  | 'compressComics'
  | 'writeBackPhotoAnnotations'
  | 'cullPhotos'
  | 'changeAttributes'
  | 'splitFile'
  | 'combineFiles'
  | 'transformGeo'
  | 'transformImages'
  | 'editPdf'
  | 'editAudioTags'
  | 'lanSend'
  | 'lanReceive'
  | 'gitCommit'
  | 'gitPull'
  | 'gitPush'
  | 'search'
  | 'compare';

/** Link kinds a Create link operation can produce (task 0168); never interchangeable. */
export type LinkKind = 'symbolicLink' | 'junction' | 'shortcut';

/** Whether a symbolic link stores its target relative to the link or as an absolute path. */
export type LinkTargetStyle = 'relative' | 'absolute';

/** Preconditions explained before a link is created. */
export type LinkRequirement = 'developerModeOrAdministrator' | 'localDirectoryTarget' | 'shellOnly';

export interface LinkRequest {
  kind: LinkKind;
  targetStyle: LinkTargetStyle;
}

export interface LinkKindOption {
  kind: LinkKind;
  supportsRelative: boolean;
  requirements: readonly LinkRequirement[];
  suggestedName: string;
}

/** Sources of a planned copy/move whose names already exist in its destination (task 0062). */
export interface TransferConflicts {
  /** Existing names, in source order. */
  readonly names: readonly string[];
  /** False when only a leading subset of a very large selection was checked. */
  readonly complete: boolean;
}

/** Link kinds supported for one target/destination pair, most portable first. */
export interface LinkOptions {
  kinds: readonly LinkKindOption[];
}

export interface LinkOptionsRequest {
  target: Location;
  destination: Location;
}

/** Operation lifecycle states (spec §17). */
export type OperationState =
  | 'queued'
  | 'planning'
  | 'running'
  | 'paused'
  | 'waitingForConflictResolution'
  | 'cancelling'
  | 'cancelled'
  | 'completed'
  | 'completedWithWarnings'
  | 'failed'
  | 'interrupted';

/** Conflict policies (spec §17). Only ask/skip/overwrite/renameNew are reliably implemented initially. */
export type ConflictPolicy =
  | 'ask'
  | 'skip'
  | 'overwrite'
  | 'renameNew'
  | 'keepNewer'
  | 'overwriteOlder'
  | 'overwriteIfSizeDiffers';

/** Progress for a running operation (spec §17). */
export interface OperationProgress {
  completedItems: number;
  totalItems?: number;
  completedBytes: number;
  totalBytes?: number;
  currentEntry?: EntryRef;
  bytesPerSecond?: number;
}

/**
 * A mutating file operation represented as a job (spec §17). No backend DTO
 * exists yet (the operation engine lands in tasks 0037+); fields mirror the
 * domain `Operation` struct until then.
 */
export interface Operation {
  id: OperationId;
  kind: OperationKind;
  state: OperationState;
  sources: readonly EntryRef[];
  destination?: Location;
  progress: OperationProgress;
  conflictPolicy: ConflictPolicy;
  createdAt: string;
  startedAt?: string;
  completedAt?: string;
  /** One-based scheduler position while the operation is queued. */
  queuePosition?: number;
  /** Backend-provided completion summary retained in the operation centre. */
  result?: OperationResult;
  /** Entry-level warnings collected for completed-with-warnings operations. */
  errors?: readonly OperationEntryError[];
  /** Why the operation failed as a whole. */
  failure?: OperationFailure;
  /** Backend-evaluated undo availability for retained history. */
  undo?: OperationUndo;
  /** Original operation reversed by an undo job. */
  undoOf?: OperationId;
  /** The automation rule that started it (task 0533). */
  origin?: string;
  /** How verification of the copied files went, when it was requested (task 0302). */
  verification?: OperationVerification;
}

/** Per-outcome counts of the files a transfer verified against their source. */
export interface OperationVerification {
  verified: number;
  /** Of `verified`, the files settled by the provider's own hash without reading back. */
  verifiedByProviderHash?: number;
  mismatched: number;
  notVerified: number;
  skipped: number;
  /** How each published file was checked; filled once the operation ended. */
  files?: readonly VerifiedFile[];
  /** Published files that `files` has no room for. */
  filesOmitted?: number;
}

export interface VerifiedFile {
  source: Location;
  method: 'providerHash' | 'readBack' | 'notVerified';
}

export interface OperationUndo {
  available: boolean;
  reason?: string;
  /** Stable code for `reason`; the UI localises it and falls back to the English `reason`. */
  reasonCode?: string;
  operationId?: OperationId;
}

export interface OperationResult {
  message: string;
  /** Stable code for `message`; the UI localises it and falls back to the English `message`. */
  code?: string;
  /** Interpolation values (counts) for `code`. */
  params?: Readonly<Record<string, string>>;
  details?: Readonly<Record<string, unknown>>;
}

export interface OperationFailure {
  code: string;
  message: string;
  details?: Readonly<Record<string, unknown>>;
}

export interface OperationEntryError {
  entry: EntryRef;
  message: string;
  /** Stable code for `message`; the UI localises it and falls back to the English `message`. */
  code?: string;
  /** Interpolation values (names, sizes, counts) for `code`. */
  params?: Readonly<Record<string, string>>;
}

/** Companion files (a photo's sidecars) that travel with an operation's sources (task 0432). */
export interface OperationCompanions {
  /** Sources that have companion rules, shown as "photos". */
  readonly primaryCount: number;
  readonly companions: readonly { readonly location: Location; readonly primary: Location }[];
}
