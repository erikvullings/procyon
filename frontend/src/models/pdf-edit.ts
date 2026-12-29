/** PDF tools (task 0537); mirrors the `editPdf` request. */
export type PdfAction =
  | 'merge'
  | 'split'
  | 'extract'
  | 'delete'
  | 'rotate'
  | 'imagesToPdf'
  | 'compress'
  | 'arrange';

export type PdfPageSize = 'fit' | 'a4' | 'letter';

export type PdfCompression = 'screen' | 'email' | 'print';

/** One page of the result of `arrange`. */
export interface PdfPageEdit {
  /** Page number in the source, from 1. */
  readonly page: number;
  /** Extra clockwise rotation: 0, 90, 180 or 270. */
  readonly rotate: number;
}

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
  /** Name of the result of `merge`, `imagesToPdf` and `arrange`. */
  readonly name?: string;
  /** Name of each part of `split`: `{name}` is the source's name, `{n}` the part's number. */
  readonly nameTemplate?: string;
  /** The pages of the result of `arrange`, in order. */
  readonly arrangement?: PdfPageEdit[];
}
