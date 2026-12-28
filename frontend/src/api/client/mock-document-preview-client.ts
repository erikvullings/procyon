import type {
  Certificate,
  CertificateFile,
  ExecutableInfo,
  FontInfo,
  Location,
  MailPreview,
} from '../../models';
import type { DocumentPreviewClient } from './document-preview-client';

/** Opens the mock PKCS#12 archive; a fixture value, not a secret. */
export const MOCK_P12_PASSWORD = 'fixture-password';

const CERTIFICATE: Certificate = {
  subject: 'CN=specimen.example, O=Procyon Test',
  issuer: 'CN=specimen.example, O=Procyon Test',
  serial: '12:34',
  notBefore: 1_798_000_000,
  notAfter: 2_113_000_000,
  subjectAltNames: ['DNS:specimen.example', 'IP:127.0.0.1'],
  keyAlgorithm: 'RSA',
  keyBits: 2048,
  signatureAlgorithm: 'SHA-256 with RSA',
  sha256:
    '77:85:DA:67:0F:4C:AB:A2:91:5F:91:20:11:2D:95:0E:55:A3:4D:26:DA:E2:9D:03:49:40:0C:56:92:7F:87:3C',
  isCa: true,
  selfIssued: true,
};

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

  readExecutable(): Promise<ExecutableInfo> {
    return Promise.resolve({
      format: 'PE32+',
      kind: 'executable',
      architectures: [
        {
          name: 'x86-64',
          bits: 64,
          entry: '0x1400',
          signed: false,
          sections: [{ name: '.text', size: 4096 }],
        },
      ],
      facts: [
        { field: 'name', value: 'Procyon Test' },
        { field: 'version', value: '1.0.0' },
      ],
    });
  }

  readMail(): Promise<MailPreview> {
    return Promise.resolve({
      subject: 'Specimen message',
      from: 'Ada <ada@example.com>',
      to: 'Bo <bo@example.com>',
      date: 1_796_117_400,
      text: 'See the attached figures.',
      html:
        '<p>See the attached <b>figures</b>.</p><img src="cid:dot" alt="dot">' +
        '<img src="https://example.com/pixel.png" alt="tracker">' +
        '<a href="https://example.com/">site</a><script>alert(1)</script>',
      inlineImages: [
        {
          contentId: 'dot',
          dataUri:
            'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
        },
      ],
      attachments: [{ name: 'figures.csv', contentType: 'text/csv', size: 8 }],
      truncated: false,
    });
  }

  readCertificates(location: Location, password?: string): Promise<CertificateFile> {
    const archive = /\.(p12|pfx)$/i.test(location.uri);
    const locked = archive && password !== MOCK_P12_PASSWORD;
    return Promise.resolve({
      certificates: locked ? [] : [CERTIFICATE],
      hasPrivateKey: archive && !locked,
      password: locked ? (password === undefined ? 'required' : 'rejected') : 'notNeeded',
      truncated: false,
    });
  }
}
