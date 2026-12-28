import type {
  CertificateFile,
  ExecutableInfo,
  FontInfo,
  Location,
  MailPreview,
} from '../../models';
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

  readExecutable(location: Location, signal?: AbortSignal): Promise<ExecutableInfo> {
    return this.invoke<ExecutableInfo>('read_executable', { request: { location } }, signal);
  }

  readMail(location: Location, signal?: AbortSignal): Promise<MailPreview> {
    return this.invoke<MailPreview>('read_mail', { request: { location } }, signal);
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
