import { describe, expect, it, vi } from 'vitest';
import type { Operation, OperationEntryError } from '../../models';
import { createPdfPasswordRetry } from './pdf-password-retry';
import { DEFAULT_PDF_FORM } from './pdf-tools-form';

const file = (name: string) => ({ name, location: { providerId: 'mock', uri: `mock:///${name}` } });
const files = [file('a.pdf'), file('b.pdf')];

function error(name: string, reason: string): OperationEntryError {
  return {
    entry: { id: name, location: { uri: `mock:///${name}` } },
    message: reason,
    code: 'pdfNotEdited',
    params: { name, reason },
  } as unknown as OperationEntryError;
}

function settled(id: string, errors: readonly OperationEntryError[]): Operation {
  return { id, kind: 'editPdf', state: 'completedWithWarnings', errors } as unknown as Operation;
}

describe('PDF password retry', () => {
  it('asks again for the files that need a password', () => {
    const open = vi.fn();
    const retry = createPdfPasswordRetry(open);
    const form = { ...DEFAULT_PDF_FORM, action: 'rotate' as const, password: 'wrong' };
    retry.started('1', { files, form });

    retry.settled(settled('1', [error('b.pdf', 'passwordRequired')]));
    retry.settled(settled('1', [error('b.pdf', 'passwordRequired')]));

    expect(open).toHaveBeenCalledExactlyOnceWith({
      files: [files[1]],
      actions: ['rotate'],
      form: { ...form, password: '' },
      needsPassword: true,
    });
  });

  it('asks for every file again when they are joined into one', () => {
    const open = vi.fn();
    const retry = createPdfPasswordRetry(open);
    const form = { ...DEFAULT_PDF_FORM, action: 'merge' as const };
    retry.started('1', { files, form });

    retry.settled(settled('1', [error('b.pdf', 'passwordRequired')]));

    expect(open.mock.calls[0]?.[0].files).toEqual(files);
  });

  it('asks when the operation settled before its start was answered', () => {
    const open = vi.fn();
    const retry = createPdfPasswordRetry(open);

    retry.settled(settled('1', [error('a.pdf', 'passwordRequired')]));
    retry.started('1', { files, form: DEFAULT_PDF_FORM });

    expect(open).toHaveBeenCalledOnce();
  });

  it('stays quiet about other failures and other operations', () => {
    const open = vi.fn();
    const retry = createPdfPasswordRetry(open);
    retry.started('1', { files, form: DEFAULT_PDF_FORM });

    retry.settled(settled('2', [error('a.pdf', 'passwordRequired')]));
    retry.settled(settled('1', [error('a.pdf', 'unreadable')]));

    expect(open).not.toHaveBeenCalled();
  });
});
