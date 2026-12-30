import type { OperationClient } from '../../api/client/operation-client.ts';
import type {
  ArchiveCreateOptions,
  ArchiveFormat,
  AudioTagEdit,
  ChangeAttributes,
  ComicCompression,
  ConflictPolicy,
  GeoTransform,
  ImageMetadataEdit,
  ImageTransform,
  LinkRequest,
  Location,
  Operation,
  OperationCompanions,
  OperationKind,
  PdfEdit,
  SplitFile,
  TransferConflicts,
} from '../../models';
import { perfMark } from '../../utilities/perf';
import {
  readKeepModifiedTimes,
  readKeepWindowsMetadata,
  readVerifyTransfers,
} from './verify-preference';

export interface OperationsController {
  /** Copies `sources` into `destination`; `conflictPolicy` defaults to asking per conflict. */
  copy(
    sources: readonly Location[],
    destination: Location,
    signal?: AbortSignal,
    conflictPolicy?: ConflictPolicy,
  ): Promise<Operation | undefined>;
  /** Moves `sources` into `destination`; `conflictPolicy` defaults to asking per conflict. */
  move(
    sources: readonly Location[],
    destination: Location,
    signal?: AbortSignal,
    conflictPolicy?: ConflictPolicy,
  ): Promise<Operation | undefined>;
  trash(sources: readonly Location[], signal?: AbortSignal): Promise<Operation | undefined>;
  delete(
    sources: readonly Location[],
    permanentDeleteConfirmed: boolean,
    overrideReadOnly: boolean,
    signal?: AbortSignal,
  ): Promise<Operation | undefined>;
  /** Extracts everything in an archive (its root location) into `destination`, the archive's own
   * folder rather than a folder named after it. Resolves to `undefined` for an empty archive. */
  extract(
    archiveRoot: Location,
    destination: Location,
    signal?: AbortSignal,
  ): Promise<Operation | undefined>;
  pack(
    sources: readonly Location[],
    destination: Location,
    moveSources: boolean,
    format: ArchiveFormat,
    compressionLevel?: number,
    options?: ArchiveCreateOptions,
    signal?: AbortSignal,
  ): Promise<Operation>;
  createDirectory(
    location: Location,
    name: string,
    createIntermediateDirectories?: boolean,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Creates an empty file at `location` (Shift+F4). */
  createFile(location: Location, name: string, signal?: AbortSignal): Promise<Operation>;
  /** Downloads `url` into a new file; it never overwrites (task 0528). */
  downloadFile(
    location: Location,
    name: string,
    url: string,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Creates a file holding `content`; like {@link createFile} it never overwrites (task 0264). */
  createTextFile(
    location: Location,
    name: string,
    content: string,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Rewrites the metadata of image files in place; undoable when the original is kept (task 0274). */
  editImageMetadata(
    sources: readonly Location[],
    edit: ImageMetadataEdit,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Compresses the CBR/CBZ comics in the sources (folders are searched) as a job (task 0562). */
  compressComics(
    sources: readonly Location[],
    options: ComicCompression,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /**
   * Changes permissions, ownership or Windows attributes of the sources, optionally recursively, as
   * a cancellable job; undoable while the entries keep the values it set (task 0258).
   */
  changeAttributes(
    sources: readonly Location[],
    change: ChangeAttributes,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /**
   * Cuts each source file into numbered parts (`name.001`, …) in `destination` (next to the source
   * when omitted), optionally with a BLAKE3 manifest; a cancellable, undoable job (task 0257).
   */
  splitFile(
    sources: readonly Location[],
    split: SplitFile,
    destination?: Location,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /**
   * Joins the numbered parts the selected files belong to into one file in `destination` (next to
   * the parts when omitted), verifying the manifest when one exists (task 0257).
   */
  combineFiles(
    parts: readonly Location[],
    destination?: Location,
    name?: string,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Resizes, converts, rotates or strips pictures into new files (task 0536). */
  transformImages(
    sources: readonly Location[],
    transform: ImageTransform,
    destination?: Location,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Merges, splits, edits or compresses PDFs into new files (task 0537). */
  editPdf(sources: readonly Location[], edit: PdfEdit, signal?: AbortSignal): Promise<Operation>;
  /** Rewrites audio tags, one undoable operation (task 0538). */
  editAudioTags(
    sources: readonly Location[],
    edit: AudioTagEdit,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Converts geographic files into new files next to them (task 0281). */
  transformGeo(
    sources: readonly Location[],
    transform: GeoTransform,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Creates a link named `name` in `destination` that points at `target` (task 0168). */
  createLink(
    target: Location,
    destination: Location,
    name: string,
    link: LinkRequest,
    signal?: AbortSignal,
  ): Promise<Operation>;
  /** Resolves to nothing when the person cancelled the question about links (task 0531). */
  rename(
    source: Location,
    destination: Location,
    signal?: AbortSignal,
  ): Promise<Operation | undefined>;
  /** `allowPartial` keeps the finished renames when one fails; the default is all or nothing. */
  multiRename(
    sources: readonly Location[],
    destinations: readonly Location[],
    signal?: AbortSignal,
    options?: { readonly allowPartial?: boolean },
  ): Promise<Operation>;
  /** Copy-with-rename in the same directory ("Duplicate", Shift+F5, TASKS/0042). */
  duplicate(sources: readonly Location[], signal?: AbortSignal): Promise<Operation>;
}

export type ConfirmableOperationKind = 'copy' | 'move' | 'trash';

export interface OperationConfirmationRequest {
  readonly kind: ConfirmableOperationKind;
  readonly sources: readonly Location[];
  readonly destination?: Location;
  /** Sources that already exist in the destination (copy/move), when they could be determined
   * up front; the dialog then asks for the conflict policy itself. */
  readonly conflicts?: TransferConflicts;
  /** Sidecars that travel with the sources (task 0432), when they could be determined. */
  readonly companions?: OperationCompanions;
}

/** Looks up which companion files would follow `sources`; `undefined` when not known. */
export type CompanionLookup = (
  kind: OperationKind,
  sources: readonly Location[],
  signal?: AbortSignal,
) => Promise<OperationCompanions | undefined>;

/** How long the confirmation waits for the conflict lookup (e.g. a slow remote destination)
 * before opening without it; the job then still asks per conflict as before. */
export const CONFLICT_LOOKUP_TIMEOUT_MS = 1_500;

/** Resolves `lookup`, or `undefined` once `timeoutMs` passes or the lookup fails. */
async function boundedLookup<T>(
  lookup: Promise<T | undefined>,
  timeoutMs: number,
): Promise<T | undefined> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<undefined>((resolve) => {
    timer = setTimeout(() => resolve(undefined), timeoutMs);
  });
  try {
    return await Promise.race([lookup.catch(() => undefined), timeout]);
  } finally {
    clearTimeout(timer);
  }
}

/** The user's answer: `undefined` cancels; otherwise the conflict policy the job should use. */
export type OperationConfirmationDecision = ConflictPolicy | undefined;

/** Looks up a planned transfer's existing names; resolves `undefined` when that isn't known. */
export type TransferConflictLookup = (
  sources: readonly Location[],
  destination: Location,
  signal?: AbortSignal,
) => Promise<TransferConflicts | undefined>;

/**
 * Asks before a routine copy, move or Trash (the `confirmFileOperations` setting). For a copy or
 * move it first looks up which sources already exist in the destination, so one dialog both
 * confirms the transfer and picks the conflict policy, instead of a confirmation followed by a
 * conflict prompt mid-job (task 0062). A caller-supplied policy, or a disabled confirmation,
 * passes straight through; the job still re-checks every entry while it runs.
 */
export function withOperationConfirmation(
  delegate: OperationsController,
  enabled: () => boolean,
  confirm: (request: OperationConfirmationRequest) => Promise<OperationConfirmationDecision>,
  findConflicts?: TransferConflictLookup,
  findCompanions?: CompanionLookup,
): OperationsController {
  async function confirmed(
    request: OperationConfirmationRequest,
    signal: AbortSignal | undefined,
    start: (conflictPolicy: ConflictPolicy | undefined) => Promise<Operation | undefined>,
  ): Promise<Operation | undefined> {
    if (signal?.aborted) return undefined;
    if (!enabled()) return start(undefined);
    const conflicts =
      request.destination === undefined || findConflicts === undefined
        ? undefined
        : await boundedLookup(
            findConflicts(request.sources, request.destination, signal),
            CONFLICT_LOOKUP_TIMEOUT_MS,
          );
    const companions =
      findCompanions === undefined
        ? undefined
        : await boundedLookup(
            findCompanions(request.kind, request.sources, signal),
            CONFLICT_LOOKUP_TIMEOUT_MS,
          );
    if (signal?.aborted) return undefined;
    const withConflicts =
      conflicts === undefined || conflicts.names.length === 0 ? request : { ...request, conflicts };
    const decision = await confirm(
      companions === undefined || companions.companions.length === 0
        ? withConflicts
        : { ...withConflicts, companions },
    );
    if (decision === undefined || signal?.aborted) return undefined;
    return start(decision);
  }

  return {
    ...delegate,
    copy: (sources, destination, signal, conflictPolicy) =>
      conflictPolicy === undefined
        ? confirmed({ kind: 'copy', sources, destination }, signal, (policy) =>
            delegate.copy(sources, destination, signal, policy),
          )
        : delegate.copy(sources, destination, signal, conflictPolicy),
    move: (sources, destination, signal, conflictPolicy) =>
      conflictPolicy === undefined
        ? confirmed({ kind: 'move', sources, destination }, signal, (policy) =>
            delegate.move(sources, destination, signal, policy),
          )
        : delegate.move(sources, destination, signal, conflictPolicy),
    trash: (sources, signal) =>
      confirmed({ kind: 'trash', sources }, signal, () => delegate.trash(sources, signal)),
  };
}

export function withPermanentDeleteConfirmation(
  delegate: OperationsController,
  confirm: (sources: readonly Location[]) => Promise<boolean>,
  findCompanions?: CompanionLookup,
): OperationsController {
  return {
    ...delegate,
    async delete(sources, permanentDeleteConfirmed, overrideReadOnly, signal) {
      if (signal?.aborted) return undefined;
      if (!permanentDeleteConfirmed) {
        // The dialog names every file that will go, sidecars included.
        const companions =
          findCompanions === undefined
            ? undefined
            : await boundedLookup(
                findCompanions('delete', sources, signal),
                CONFLICT_LOOKUP_TIMEOUT_MS,
              );
        const named = [
          ...sources,
          ...(companions?.companions.map((entry) => entry.location) ?? []),
        ];
        if (!(await confirm(named))) return undefined;
      }
      if (signal?.aborted) return undefined;
      return delegate.delete(sources, true, overrideReadOnly, signal);
    },
  };
}

export function withActiveSourceGuard(
  delegate: OperationsController,
  active: () => readonly Operation[],
): OperationsController {
  const pending: (readonly Location[])[] = [];
  const submitted: { readonly operation: Operation; readonly at: number }[] = [];
  const overlaps = (left: Location, right: Location) => {
    if (left.providerId !== right.providerId) return false;
    const a = left.uri.replace(/\/+$/, '');
    const b = right.uri.replace(/\/+$/, '');
    return a === b || a.startsWith(`${b}/`) || b.startsWith(`${a}/`);
  };
  const guarded = (
    sources: readonly Location[],
    start: () => Promise<Operation | undefined>,
  ): Promise<Operation | undefined> => {
    const current = active();
    for (let index = submitted.length - 1; index >= 0; index--) {
      const candidate = submitted[index];
      if (
        candidate === undefined ||
        Date.now() - candidate.at > 5_000 ||
        current.some((operation) => operation.id === candidate.operation.id)
      ) {
        submitted.splice(index, 1);
      }
    }
    const existing = [...current, ...submitted.map(({ operation }) => operation)].find(
      (operation) =>
        ['delete', 'copy', 'move'].includes(operation.kind) &&
        !['completed', 'completedWithWarnings', 'cancelled', 'failed', 'interrupted'].includes(
          operation.state,
        ) &&
        sources.some((source) =>
          operation.sources.some((entry) => overlaps(source, entry.location)),
        ),
    );
    if (existing !== undefined) return Promise.resolve(existing);
    if (
      pending.some((locations) =>
        sources.some((source) => locations.some((location) => overlaps(source, location))),
      )
    ) {
      return Promise.resolve(undefined);
    }
    pending.push(sources);
    return start()
      .then((operation) => {
        if (operation !== undefined) submitted.push({ operation, at: Date.now() });
        return operation;
      })
      .finally(() => {
        pending.splice(pending.indexOf(sources), 1);
      });
  };
  return {
    ...delegate,
    copy: (sources, destination, signal, conflictPolicy) =>
      guarded(sources, () => delegate.copy(sources, destination, signal, conflictPolicy)),
    move: (sources, destination, signal, conflictPolicy) =>
      guarded(sources, () => delegate.move(sources, destination, signal, conflictPolicy)),
    delete: (sources, confirmed, overrideReadOnly, signal) =>
      guarded(sources, () => delegate.delete(sources, confirmed, overrideReadOnly, signal)),
  };
}

/** Lists the top-level entries of an archive root; supplied by the host, which owns listing. */
export type ListArchiveRoot = (archiveRoot: Location, signal?: AbortSignal) => Promise<Location[]>;

export function createOperationsController(
  rawClient: OperationClient,
  listArchiveRoot?: ListArchiveRoot,
): OperationsController {
  const client: Pick<OperationClient, 'startOperation'> = {
    async startOperation(request, signal) {
      perfMark('op-start-request', { type: request.type });
      const operation = await rawClient.startOperation(request, signal);
      perfMark('op-start-returned', { type: request.type, state: operation.state });
      return operation;
    },
  };
  return {
    copy(sources, destination, signal, conflictPolicy = 'ask') {
      return client.startOperation(
        {
          type: 'copy',
          sources,
          destination,
          conflictPolicy,
          ...(readVerifyTransfers() ? { verifyTransfer: true } : {}),
          ...(readKeepModifiedTimes() ? {} : { keepModifiedTimes: false }),
          ...(readKeepWindowsMetadata() ? { keepWindowsMetadata: true } : {}),
        },
        signal,
      );
    },

    move(sources, destination, signal, conflictPolicy = 'ask') {
      return client.startOperation({ type: 'move', sources, destination, conflictPolicy }, signal);
    },

    trash(sources, signal) {
      return client.startOperation({ type: 'trash', sources, conflictPolicy: 'ask' }, signal);
    },

    delete(sources, permanentDeleteConfirmed, overrideReadOnly, signal) {
      return client.startOperation(
        {
          type: 'delete',
          sources,
          conflictPolicy: 'ask',
          permanentDeleteConfirmed,
          overrideReadOnly,
        },
        signal,
      );
    },

    async extract(archiveRoot, destination, signal) {
      if (listArchiveRoot === undefined) throw new Error('Archive listing is not available');
      const sources = await listArchiveRoot(archiveRoot, signal);
      if (sources.length === 0) return undefined;
      return client.startOperation(
        { type: 'copy', sources, destination, conflictPolicy: 'ask' },
        signal,
      );
    },

    pack(sources, destination, moveSources, format, compressionLevel, options, signal) {
      return client.startOperation(
        {
          type: moveSources ? 'moveToArchive' : 'createArchive',
          sources,
          destination,
          conflictPolicy: 'ask',
          archiveFormat: format,
          archiveCompressionLevel: compressionLevel,
          archiveOptions: options,
        },
        signal,
      );
    },

    createDirectory(location, name, createIntermediateDirectories = false, signal) {
      return client.startOperation(
        {
          type: 'createDirectory',
          sources: [],
          destination: location,
          conflictPolicy: 'ask',
          name,
          createIntermediateDirectories,
        },
        signal,
      );
    },

    createFile(location, name, signal) {
      return client.startOperation(
        {
          type: 'createFile',
          sources: [],
          destination: location,
          conflictPolicy: 'ask',
          name,
        },
        signal,
      );
    },

    transformImages(sources, transform, destination, signal) {
      return client.startOperation(
        {
          type: 'transformImages',
          sources,
          ...(destination === undefined ? {} : { destination }),
          conflictPolicy: 'ask',
          imageTransform: transform,
        },
        signal,
      );
    },

    editPdf(sources, edit, signal) {
      return client.startOperation(
        { type: 'editPdf', sources, conflictPolicy: 'ask', pdfEdit: edit },
        signal,
      );
    },

    editAudioTags(sources, edit, signal) {
      return client.startOperation(
        { type: 'editAudioTags', sources, conflictPolicy: 'ask', audioTagEdit: edit },
        signal,
      );
    },

    transformGeo(sources, transform, signal) {
      return client.startOperation(
        { type: 'transformGeo', sources, conflictPolicy: 'ask', geoTransform: transform },
        signal,
      );
    },

    splitFile(sources, split, destination, signal) {
      return client.startOperation(
        {
          type: 'splitFile',
          sources,
          conflictPolicy: 'ask',
          splitFile: split,
          ...(destination === undefined ? {} : { destination }),
        },
        signal,
      );
    },

    combineFiles(parts, destination, name, signal) {
      return client.startOperation(
        {
          type: 'combineFiles',
          sources: parts,
          conflictPolicy: 'ask',
          ...(destination === undefined ? {} : { destination }),
          ...(name === undefined ? {} : { name }),
        },
        signal,
      );
    },

    changeAttributes(sources, change, signal) {
      return client.startOperation(
        { type: 'changeAttributes', sources, conflictPolicy: 'ask', attributeChange: change },
        signal,
      );
    },

    editImageMetadata(sources, edit, signal) {
      return client.startOperation(
        { type: 'editImageMetadata', sources, conflictPolicy: 'ask', imageMetadataEdit: edit },
        signal,
      );
    },

    compressComics(sources, options, signal) {
      return client.startOperation(
        { type: 'compressComics', sources, conflictPolicy: 'ask', comicCompression: options },
        signal,
      );
    },

    downloadFile(location, name, url, signal) {
      return client.startOperation(
        {
          type: 'createFile',
          sources: [],
          destination: location,
          conflictPolicy: 'ask',
          name,
          sourceUrl: url,
        },
        signal,
      );
    },

    createTextFile(location, name, content, signal) {
      return client.startOperation(
        {
          type: 'createFile',
          sources: [],
          destination: location,
          conflictPolicy: 'ask',
          name,
          initialContent: content,
        },
        signal,
      );
    },

    createLink(target, destination, name, link, signal) {
      return client.startOperation(
        {
          type: 'createLink',
          sources: [target],
          destination,
          conflictPolicy: 'ask',
          name,
          link,
        },
        signal,
      );
    },

    rename(source, destination, signal) {
      return client.startOperation(
        { type: 'rename', sources: [source], destination, conflictPolicy: 'ask' },
        signal,
      );
    },

    multiRename(sources, destinations, signal, options) {
      return client.startOperation(
        {
          type: 'rename',
          sources,
          destinations,
          conflictPolicy: 'ask',
          ...(options?.allowPartial === true ? { allowPartial: true } : {}),
        },
        signal,
      );
    },

    duplicate(sources, signal) {
      return client.startOperation({ type: 'duplicate', sources, conflictPolicy: 'ask' }, signal);
    },
  };
}
