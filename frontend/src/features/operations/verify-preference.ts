/** The "verify copied files" choice, remembered per viewer between operations (task 0302). */
const STORAGE_KEY = 'fm.verifyCopiedFiles';

/** Whether copies should be verified; off unless the user ticked the box before. */
export function readVerifyTransfers(): boolean {
  try {
    return globalThis.localStorage?.getItem(STORAGE_KEY) === 'true';
  } catch {
    return false;
  }
}

export function writeVerifyTransfers(verify: boolean): void {
  try {
    globalThis.localStorage?.setItem(STORAGE_KEY, String(verify));
  } catch {
    // Verification still works for this operation when storage is unavailable.
  }
}

const KEEP_TIMES_KEY = 'fm.keepModifiedTimes';

/** Whether copies across providers keep modification times; on unless the user unticked it. */
export function readKeepModifiedTimes(): boolean {
  try {
    return globalThis.localStorage?.getItem(KEEP_TIMES_KEY) !== 'false';
  } catch {
    return true;
  }
}

export function writeKeepModifiedTimes(keep: boolean): void {
  try {
    globalThis.localStorage?.setItem(KEEP_TIMES_KEY, String(keep));
  } catch {
    // The choice still applies to this operation when storage is unavailable.
  }
}

const WINDOWS_METADATA_KEY = 'fm.keepWindowsMetadata';

/** Whether local copies carry Windows streams and permissions; off unless the user ticked it. */
export function readKeepWindowsMetadata(): boolean {
  try {
    return globalThis.localStorage?.getItem(WINDOWS_METADATA_KEY) === 'true';
  } catch {
    return false;
  }
}

export function writeKeepWindowsMetadata(keep: boolean): void {
  try {
    globalThis.localStorage?.setItem(WINDOWS_METADATA_KEY, String(keep));
  } catch {
    // The choice still applies to this operation when storage is unavailable.
  }
}
