import type { FontInfo } from '../../models';
import type { DocumentPreviewClient } from './document-preview-client';

/** What the backend would report for the fixtures in `mock-document-fixtures`. */
export class MockDocumentPreviewClient implements DocumentPreviewClient {
  readFontInfo(): Promise<FontInfo> {
    return Promise.resolve({
      family: 'Procyon Test',
      style: 'Regular',
      fullName: 'Procyon Test Regular',
      version: 'Version 1.0',
      codepoints: [32, 65, 66, 67],
      codepointCount: 4,
    });
  }
}
