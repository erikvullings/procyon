import { downloadUrl, downloadZipUrl, uploadFileInChunks } from '../api/client/browser-transfer';
import type { OperationClient } from '../api/client/operation-client';
import type { WorkspaceClient } from '../api/client/workspace-client';
import { formatBytes } from '../features/chat/chat-context';
import type { BackgroundJob } from '../features/operations/operation-centre';
import { isActiveOperation } from '../features/operations/operation-state';
import {
  type BrowserTransferController,
  createBrowserTransferController,
  type TransferControls,
  type UploadItem,
} from '../features/transfer/browser-transfer-controller';
import { t } from '../i18n';
import type { EntrySummary, Location } from '../models';

/** How long a folder creation may take before the upload gives up on it. */
const FOLDER_TIMEOUT_MS = 15_000;

export interface BrowserTransferWiringHost {
  readonly client: () => Pick<
    OperationClient & WorkspaceClient,
    'calculateFolderSize' | 'listOperations' | 'startOperation'
  >;
  /** Asks the person in the app's own dialog; resolves true on confirm. */
  readonly confirm: (message: string) => Promise<boolean>;
  /** Shows a transient status line. */
  readonly setStatus: (message: string | undefined) => void;
  /** Shows a message the person must not miss. */
  readonly toast: (message: string) => void;
  /** Asks the shell to redraw after a job changed. */
  readonly redraw: () => void;
}

export interface BrowserTransferWiring {
  readonly controller: BrowserTransferController;
  /** Upload batches for the operation centre, running ones first. */
  jobs(): readonly BackgroundJob[];
  /** Handles the browser-transfer core actions; false for any other action. */
  runAction(
    actionId: string,
    directory: Location | undefined,
    entries: readonly EntrySummary[],
  ): boolean;
}

function childLocation(parent: Location, path: readonly string[]): Location {
  const base = parent.uri.replace(/\/+$/u, '');
  return { ...parent, uri: `${base}/${path.map(encodeURIComponent).join('/')}` };
}

/** Opens the browser's file or folder picker and resolves with the chosen files. */
function pickFiles(folder: boolean): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.multiple = true;
    if (folder) input.setAttribute('webkitdirectory', '');
    input.style.display = 'none';
    input.addEventListener('change', () => {
      resolve(Array.from(input.files ?? []));
      input.remove();
    });
    input.addEventListener('cancel', () => {
      resolve([]);
      input.remove();
    });
    document.body.append(input);
    input.click();
  });
}

/** Folder structure of picked files: `webkitRelativePath` is `folder/sub/name`. */
export function itemsFromPickedFiles(files: readonly File[]): UploadItem[] {
  return files.map((file) => {
    const relative = (file as File & { webkitRelativePath?: string }).webkitRelativePath ?? '';
    const parts = relative.split('/').filter((part) => part.length > 0);
    return { file, directories: parts.slice(0, -1) };
  });
}

export function createBrowserTransferWiring(
  host: BrowserTransferWiringHost,
): BrowserTransferWiring {
  async function waitForFinish(operationId: string): Promise<void> {
    const deadline = Date.now() + FOLDER_TIMEOUT_MS;
    while (Date.now() < deadline) {
      const operation = (await host.client().listOperations()).find(
        (candidate) => candidate.id === operationId,
      );
      if (operation !== undefined && !isActiveOperation(operation)) return;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error(t('browserTransfer', 'uploadFailed', { name: '', reason: 'timeout' }));
  }

  let jobCounter = 0;
  const jobs: {
    id: string;
    title: string;
    detail: string;
    finished: boolean;
    paused: boolean;
    controls: TransferControls;
  }[] = [];
  const controller = createBrowserTransferController({
    uploadFile: (directory, file, options) =>
      uploadFileInChunks(directory, file, {
        ...(options.onProgress === undefined ? {} : { onProgress: options.onProgress }),
        ...(options.signal === undefined ? {} : { signal: options.signal }),
        ...(options.whilePaused === undefined ? {} : { whilePaused: options.whilePaused }),
      }),
    async ensureDirectory(parent, path) {
      const operation = await host.client().startOperation({
        type: 'createDirectory',
        sources: [],
        destination: parent,
        // An existing folder is fine: uploads merge into it.
        conflictPolicy: 'skip',
        name: path.join('/'),
        createIntermediateDirectories: true,
      });
      await waitForFinish(operation.id);
      return childLocation(parent, path);
    },
    folderBytes: async (location) =>
      (await host.client().calculateFolderSize({ location })).totalBytes,
    downloadUrl,
    downloadZipUrl,
    startBrowserDownload(url) {
      const link = document.createElement('a');
      link.href = url;
      link.rel = 'noopener';
      link.style.display = 'none';
      document.body.append(link);
      link.click();
      link.remove();
    },
    confirm: host.confirm,
    startJob(title, controls) {
      const id = `upload-${++jobCounter}`;
      const record = { id, title, detail: '', finished: false, paused: false, controls };
      jobs.push(record);
      host.redraw();
      return {
        update(detail) {
          record.detail = detail;
          host.redraw();
        },
        finish(detail) {
          record.detail = detail;
          record.finished = true;
          host.redraw();
        },
      };
    },
    notify: (message) => host.setStatus(message),
    report: (message) => {
      host.setStatus(undefined);
      host.toast(message);
    },
    text: {
      jobTitle: (count) => t('browserTransfer', 'jobTitle', { count }),
      cancelled: () => t('browserTransfer', 'cancelled'),
      uploading: (name, percent) => t('browserTransfer', 'uploading', { name, percent }),
      uploaded: (count) => t('browserTransfer', 'uploaded', { count }),
      uploadFailed: (name, reason) => t('browserTransfer', 'uploadFailed', { name, reason }),
      confirmLarge: (size) => t('browserTransfer', 'confirmLarge', { size }),
      formatBytes,
    },
  });

  return {
    controller,
    jobs: () =>
      jobs.map((job) => ({
        id: job.id,
        title: job.title,
        detail: job.detail,
        finished: job.finished,
        onCancel: job.controls.cancel,
        paused: job.paused,
        onPause: (paused: boolean) => {
          job.paused = paused;
          job.controls.pause(paused);
          host.redraw();
        },
        onDismiss: () => {
          const index = jobs.findIndex((candidate) => candidate.id === job.id);
          if (index >= 0) jobs.splice(index, 1);
          host.redraw();
        },
      })),
    runAction(actionId, directory, entries) {
      if (actionId === 'core.downloadToComputer') {
        void controller.download(entries);
        return true;
      }
      if (actionId === 'core.uploadFiles' || actionId === 'core.uploadFolder') {
        if (directory === undefined) return true;
        void pickFiles(actionId === 'core.uploadFolder').then((files) =>
          files.length === 0
            ? undefined
            : controller.uploadItems(itemsFromPickedFiles(files), directory),
        );
        return true;
      }
      return false;
    },
  };
}
