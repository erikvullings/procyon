/** Which document renderer of task 0520 claims an extension. */
export type DocumentKind =
  | 'font'
  | 'certificate'
  | 'calendar'
  | 'notebook'
  | 'mail'
  | 'executable'
  | 'model';

const EXTENSIONS: Readonly<Record<DocumentKind, readonly string[]>> = {
  font: ['ttf', 'otf', 'woff', 'woff2'],
  certificate: ['pem', 'crt', 'cer', 'der', 'p12', 'pfx'],
  calendar: ['ics', 'vcf'],
  notebook: ['ipynb'],
  mail: ['eml', 'msg'],
  model: ['glb', 'gltf', 'stl', 'obj'],
  executable: [
    'exe',
    'dll',
    'sys',
    'efi',
    'scr',
    'cpl',
    'ocx',
    'so',
    'elf',
    'ko',
    'o',
    'dylib',
    'apk',
    'app',
  ],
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

/** Whether the first bytes announce a PE, ELF or Mach-O binary. */
export function isExecutableMagic(head: ArrayLike<number>): boolean {
  const start = Array.from(head)
    .slice(0, 4)
    .map((byte) => byte.toString(16).padStart(2, '0'))
    .join('');
  return (
    start.startsWith('4d5a') ||
    ['7f454c46', 'feedface', 'feedfacf', 'cefaedfe', 'cffaedfe', 'cafebabe'].includes(start)
  );
}
