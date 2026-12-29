import type { Operation, OperationId } from '../../models';
import type { PdfToolsRequest } from './pdf-tools-dialog';
import type { PdfForm } from './pdf-tools-form';

/** What "PDF tools" was run with, to run it again with a password. */
export interface PdfRun {
  readonly files: PdfToolsRequest['files'];
  readonly form: PdfForm;
}

export interface PdfPasswordRetry {
  started(id: OperationId, run: PdfRun): void;
  settled(operation: Operation): void;
}

/** The sources an operation could not open without a password. */
function lockedSources(operation: Operation): ReadonlySet<string> {
  return new Set(
    (operation.errors ?? [])
      .filter((error) => error.params?.reason === 'passwordRequired')
      .map((error) => error.entry.location.uri),
  );
}

/** Reopens "PDF tools" asking for the password when a run reports protected input. */
export function createPdfPasswordRetry(open: (request: PdfToolsRequest) => void): PdfPasswordRetry {
  const runs = new Map<OperationId, PdfRun>();
  // A quick operation can settle before the request that started it is answered.
  const unclaimed = new Map<OperationId, ReadonlySet<string>>();

  function ask({ files, form }: PdfRun, locked: ReadonlySet<string>): void {
    const { action } = form;
    if (action === 'imagesToPdf') return;
    open({
      // A merge failed as a whole; the others have written what they could.
      files: action === 'merge' ? files : files.filter((file) => locked.has(file.location.uri)),
      actions: [action],
      form: { ...form, password: '' },
      needsPassword: true,
    });
  }

  return {
    started(id, run) {
      const locked = unclaimed.get(id);
      if (locked === undefined) runs.set(id, run);
      else {
        unclaimed.delete(id);
        ask(run, locked);
      }
    },
    settled(operation) {
      if (operation.kind !== 'editPdf') return;
      const run = runs.get(operation.id);
      runs.delete(operation.id);
      const locked = lockedSources(operation);
      if (locked.size === 0) return;
      if (run === undefined) unclaimed.set(operation.id, locked);
      else ask(run, locked);
    },
  };
}
