import type { PdfEdit, PdfPageEdit } from '../../models';
import { pdfFileName } from '../pdf-tools/pdf-tools-form';

export function defaultSaveName(source: string): string {
  return `${source.replace(/\.pdf$/i, '')}-edited.pdf`;
}

/** The request that writes `arrangement` to a new file, or `undefined` while the name is not one.
 * Protection stays unless its removal is chosen. */
export function saveEditOf({
  arrangement,
  name,
  password,
  removeProtection,
}: {
  readonly arrangement: readonly PdfPageEdit[];
  readonly name: string;
  readonly password?: string;
  readonly removeProtection: boolean;
}): PdfEdit | undefined {
  const file = pdfFileName(name);
  if (file === undefined || file === '') return undefined;
  return {
    action: 'arrange',
    arrangement: [...arrangement],
    name: file,
    ...(password === undefined ? {} : { password }),
    ...(removeProtection ? { removeProtection: true } : {}),
  };
}
