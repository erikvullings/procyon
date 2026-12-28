import type { CertificateFile, FontInfo, Location } from '../../models';
import type { DocumentPreviewClient } from './document-preview-client';

/** The adapter's error-mapping, cancellable `invoke`. */
type Invoke = <T>(
  command: string,
  args: Record<string, unknown>,
  signal?: AbortSignal,
) => Promise<T>;

export class TauriDocumentPreviewClient implements DocumentPreviewClient {
  private readonly invoke: Invoke;

  constructor(invoke: Invoke) {
    this.invoke = invoke;
  }

  readFontInfo(location: Location, signal?: AbortSignal): Promise<FontInfo> {
    return this.invoke<FontInfo>('read_font_info', { request: { location } }, signal);
  }

  readCertificates(
    location: Location,
    password?: string,
    signal?: AbortSignal,
  ): Promise<CertificateFile> {
    const request = { location, ...(password === undefined ? {} : { password }) };
    return this.invoke<CertificateFile>('read_certificates', { request }, signal);
  }
}
