import type { CertificateFile, FontInfo, Location, MailPreview } from '../../models';
import {
  readCertificates as requestReadCertificates,
  readFontInfo as requestReadFontInfo,
  readMail as requestReadMail,
} from '../generated/file-manager-api';
import type { DocumentPreviewClient } from './document-preview-client';
import { expectStatus, init } from './http-call';

export class HttpDocumentPreviewClient implements DocumentPreviewClient {
  readFontInfo(location: Location, signal?: AbortSignal): Promise<FontInfo> {
    return expectStatus('readFontInfo', 200, requestReadFontInfo({ location }, init(signal)));
  }

  readMail(location: Location, signal?: AbortSignal): Promise<MailPreview> {
    return expectStatus('readMail', 200, requestReadMail({ location }, init(signal)));
  }

  readCertificates(
    location: Location,
    password?: string,
    signal?: AbortSignal,
  ): Promise<CertificateFile> {
    return expectStatus(
      'readCertificates',
      200,
      requestReadCertificates(
        { location, ...(password === undefined ? {} : { password }) },
        init(signal),
      ),
    );
  }
}
