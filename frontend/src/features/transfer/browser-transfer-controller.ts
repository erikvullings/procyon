import type { EntrySummary, Location, Operation } from '../../models';
import { isParentEntry } from '../panes/parent-entry';

/** Selections larger than this ask before downloading (task 0527). */
export const DOWNLOAD_CONFIRM_BYTES = 1024 ** 3;

/** One file to upload and the folders between the destination and it. */
export interface UploadItem {
  readonly file: File;
  /** Folder names below the destination, outermost first; empty for a plain file. */
  readonly directories: readonly string[];
}

/** The operation-centre card of one upload batch. */
export interface TransferJob {
  update(detail: string): void;
  /** Marks the batch finished; the card then waits to be dismissed. */
  finish(detail: string): void;
}

/** The buttons of a batch's card. */
export interface TransferControls {
  cancel(): void;
  /** Holds (`true`) or continues the upload before its next chunk. */
  pause(paused: boolean): void;
}

/** What the controller needs from the host; everything is injected so it is testable. */
export interface BrowserTransferDeps {
  uploadFile(
    directory: Location,
    file: File,
    options: {
      readonly onProgress?: (received: number, total: number) => void;
      readonly signal?: AbortSignal;
      readonly whilePaused?: () => Promise<void>;
    },
  ): Promise<Operation>;
  /** Creates `path` (and parents) below `parent`; resolves once the folder exists. */
  ensureDirectory(parent: Location, path: readonly string[]): Promise<Location>;
  /** Total bytes below a folder, for the size confirmation. Rejects when it cannot be summed. */
  folderBytes(location: Location): Promise<number>;
  downloadUrl(location: Location): Promise<string>;
  downloadZipUrl(locations: readonly Location[]): Promise<string>;
  /** Starts the browser's own save of `url`. */
  startBrowserDownload(url: string): void;
  confirm(message: string): Promise<boolean>;
  /** Shows a running batch in the operation centre. */
  startJob(title: string, controls: TransferControls): TransferJob;
  /** A transient progress line (status area). */
  notify(message: string): void;
  /** A result the person must not miss (toast). */
  report(message: string): void;
  text: {
    readonly jobTitle: (count: number) => string;
    readonly cancelled: () => string;
    readonly uploading: (name: string, percent: number) => string;
    readonly uploaded: (count: number) => string;
    readonly uploadFailed: (name: string, reason: string) => string;
    readonly confirmLarge: (size: string) => string;
    readonly formatBytes: (bytes: number) => string;
  };
}

export interface BrowserTransferController {
  /** Whether a drag carries files from the person's computer rather than an in-app selection. */
  hasOsFiles(dataTransfer: DataTransfer | null | undefined): boolean;
  /** Uploads what was dropped; folders keep their structure. */
  uploadDrop(dataTransfer: DataTransfer, destination: Location): Promise<void>;
  /** Uploads items the person picked (files or a folder). */
  uploadItems(items: readonly UploadItem[], destination: Location): Promise<void>;
  /** Saves the selection: one file directly, anything else as a ZIP. */
  download(entries: readonly EntrySummary[]): Promise<void>;
}

/** The minimal slice of the (non-standard but universal) File System Entry API used here. */
export interface FsEntry {
  readonly isFile: boolean;
  readonly isDirectory: boolean;
  readonly name: string;
  file?(success: (file: File) => void, failure: (error: unknown) => void): void;
  createReader?(): {
    readEntries(success: (entries: FsEntry[]) => void, failure: (error: unknown) => void): void;
  };
}

/** Beyond this the browser refuses to walk further, as a guard against pathological drops. */
const MAX_DROPPED_FILES = 20_000;

function readAll(entry: FsEntry): Promise<FsEntry[]> {
  const reader = entry.createReader?.();
  if (reader === undefined) return Promise.resolve([]);
  return new Promise((resolve, reject) => {
    const all: FsEntry[] = [];
    const next = (): void => {
      // `readEntries` returns batches (about 100 in Chrome); an empty batch means done.
      reader.readEntries((batch) => {
        if (batch.length === 0) resolve(all);
        else {
          all.push(...batch);
          next();
        }
      }, reject);
    };
    next();
  });
}

async function walk(
  entry: FsEntry,
  directories: readonly string[],
  out: UploadItem[],
): Promise<void> {
  if (out.length >= MAX_DROPPED_FILES) return;
  if (entry.isFile && entry.file !== undefined) {
    const read = entry.file.bind(entry);
    const file = await new Promise<File>((resolve, reject) => read(resolve, reject));
    out.push({ file, directories });
  } else if (entry.isDirectory) {
    for (const child of await readAll(entry)) {
      await walk(child, [...directories, entry.name], out);
    }
  }
}

/**
 * Everything in a drop, with folder structure. The entries must be taken synchronously from the
 * `drop` event (the browser clears them afterwards), then walked asynchronously.
 */
export async function collectDroppedItems(
  dataTransfer: Pick<DataTransfer, 'items' | 'files'>,
): Promise<UploadItem[]> {
  const entries: FsEntry[] = [];
  const fallback: File[] = [];
  for (const item of Array.from(dataTransfer.items ?? [])) {
    if (item.kind !== 'file') continue;
    const entry = (
      item as DataTransferItem & { webkitGetAsEntry?: () => FsEntry | null }
    ).webkitGetAsEntry?.();
    if (entry != null) entries.push(entry);
    else {
      const file = item.getAsFile();
      if (file !== null) fallback.push(file);
    }
  }
  const out: UploadItem[] = fallback.map((file) => ({ file, directories: [] }));
  for (const entry of entries) await walk(entry, [], out);
  return out;
}

export function createBrowserTransferController(
  deps: BrowserTransferDeps,
): BrowserTransferController {
  async function uploadItems(items: readonly UploadItem[], destination: Location): Promise<void> {
    const folders = new Map<string, Promise<Location>>();
    const folderFor = (directories: readonly string[]): Promise<Location> => {
      if (directories.length === 0) return Promise.resolve(destination);
      const key = JSON.stringify(directories);
      let pending = folders.get(key);
      if (pending === undefined) {
        pending = deps.ensureDirectory(destination, directories);
        folders.set(key, pending);
      }
      return pending;
    };
    let delivered = 0;
    const abort = new AbortController();
    let held: { readonly released: Promise<void>; release(): void } | undefined;
    const pause = (paused: boolean): void => {
      if (!paused) {
        held?.release();
        held = undefined;
      } else if (held === undefined) {
        let release = (): void => undefined;
        const released = new Promise<void>((resolve) => {
          release = resolve;
        });
        held = { released, release };
      }
    };
    const whilePaused = (): Promise<void> => held?.released ?? Promise.resolve();
    const job = deps.startJob(deps.text.jobTitle(items.length), {
      // A paused upload must still notice that it was cancelled.
      cancel: () => {
        abort.abort();
        pause(false);
      },
      pause,
    });
    const say = (detail: string): void => {
      job.update(detail);
      deps.notify(detail);
    };
    for (const item of items) {
      const name = item.file.name;
      try {
        // Also between files: the next folder and upload wait, empty files included.
        await whilePaused();
        abort.signal.throwIfAborted();
        const folder = await folderFor(item.directories);
        say(deps.text.uploading(name, 0));
        await deps.uploadFile(folder, item.file, {
          signal: abort.signal,
          whilePaused,
          onProgress: (received, total) =>
            say(
              deps.text.uploading(name, total === 0 ? 100 : Math.floor((received / total) * 100)),
            ),
        });
        delivered += 1;
      } catch (error) {
        // Stop at the first failure so the person sees which file broke, not a burst of errors.
        const detail = abort.signal.aborted
          ? deps.text.cancelled()
          : deps.text.uploadFailed(name, error instanceof Error ? error.message : String(error));
        job.finish(detail);
        deps.report(detail);
        return;
      }
    }
    const done = deps.text.uploaded(delivered);
    job.finish(done);
    if (delivered > 0) deps.report(done);
  }

  return {
    hasOsFiles: (dataTransfer) => dataTransfer?.types?.includes('Files') === true,

    async uploadDrop(dataTransfer, destination) {
      // Taking the entries must happen before the first await; `collectDroppedItems` does.
      const items = await collectDroppedItems(dataTransfer);
      await uploadItems(items, destination);
    },

    uploadItems,

    async download(entries) {
      const chosen = entries.filter((entry) => !isParentEntry(entry.id));
      const [only] = chosen;
      if (only === undefined) return;
      let knownBytes = 0;
      for (const entry of chosen) {
        if (entry.kind === 'file') knownBytes += entry.size ?? 0;
        else if (entry.kind === 'directory') {
          // A folder that cannot be summed is not a reason to block the download.
          knownBytes += await deps.folderBytes(entry.location).catch(() => 0);
        }
      }
      if (
        knownBytes > DOWNLOAD_CONFIRM_BYTES &&
        !(await deps.confirm(deps.text.confirmLarge(deps.text.formatBytes(knownBytes))))
      ) {
        return;
      }
      const url =
        chosen.length === 1 && only.kind === 'file'
          ? await deps.downloadUrl(only.location)
          : await deps.downloadZipUrl(chosen.map((entry) => entry.location));
      deps.startBrowserDownload(url);
    },
  };
}
