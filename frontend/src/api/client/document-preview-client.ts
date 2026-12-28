import type { CertificateFile, FontInfo, Location } from '../../models';

/** Read-only previews of document-like files that the backend has to parse (task 0520). */
export interface DocumentPreviewClient {
  /** Names and coverage of a TrueType, OpenType, WOFF or WOFF2 file. */
  readFontInfo(location: Location, signal?: AbortSignal): Promise<FontInfo>;
  /** Public parts of a PEM, DER or PKCS#12 file. The password is used for this call only. */
  readCertificates(
    location: Location,
    password?: string,
    signal?: AbortSignal,
  ): Promise<CertificateFile>;
}
