/** Which document renderer of task 0520 claims an extension. */
export type DocumentKind = 'font' | 'certificate' | 'calendar' | 'notebook' | 'mail';

const EXTENSIONS: Readonly<Record<DocumentKind, readonly string[]>> = {
  font: ['ttf', 'otf', 'woff', 'woff2'],
  certificate: ['pem', 'crt', 'cer', 'der', 'p12', 'pfx'],
  calendar: ['ics', 'vcf'],
  notebook: ['ipynb'],
  mail: ['eml', 'msg'],
};

export function documentKindFor(extension: string | undefined): DocumentKind | undefined {
  if (extension === undefined) return undefined;
  return (Object.keys(EXTENSIONS) as DocumentKind[]).find((kind) =>
    EXTENSIONS[kind].includes(extension),
  );
}

export function isDocumentKind(kind: string): kind is DocumentKind {
  return Object.hasOwn(EXTENSIONS, kind);
}

/** Whether the kind is a text file that can also be read as such. Certificates are not: a PEM
 * file may hold a private key, which is never shown. */
export function hasDocumentSource(kind: DocumentKind): boolean {
  return kind === 'calendar' || kind === 'notebook';
}
