/** Which document renderer of task 0520 claims an extension. */
export type DocumentKind = 'font' | 'certificate';

const EXTENSIONS: Readonly<Record<DocumentKind, readonly string[]>> = {
  font: ['ttf', 'otf', 'woff', 'woff2'],
  certificate: ['pem', 'crt', 'cer', 'der', 'p12', 'pfx'],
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
