/** PDF tools (task 0537); mirrors the `editPdf` request. */
export type PdfAction =
  | 'merge'
  | 'split'
  | 'extract'
  | 'delete'
  | 'rotate'
  | 'imagesToPdf'
  | 'compress';

export type PdfPageSize = 'fit' | 'a4' | 'letter';

export type PdfCompression = 'screen' | 'email' | 'print';

export interface PdfEdit {
  readonly action: PdfAction;
  /** Page selection such as `1-3, 5, 8-`. */
  readonly pages?: string;
  /** Split into parts of this many pages. */
  readonly every?: number;
  readonly degrees?: number;
  readonly pageSize?: PdfPageSize;
  readonly compression?: PdfCompression;
  readonly password?: string;
  readonly removeProtection?: boolean;
  /** Name of the result of `merge` and `imagesToPdf`. */
  readonly name?: string;
}
