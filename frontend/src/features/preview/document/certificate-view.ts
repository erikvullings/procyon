/** The public parts of a certificate file, and the password prompt for a PKCS#12 (task 0520). */
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../../i18n';
import { formatDateTime } from '../../../i18n/format';
import type { Certificate, CertificateFile } from '../../../models';

export interface CertificateViewAttrs {
  readonly file: CertificateFile;
  readonly onUnlock: (password: string) => void;
}

function fact(label: string, value: m.Children): m.Children {
  return [m('dt', label), m('dd', value)];
}

function validity(certificate: Certificate, now: number): string | undefined {
  if (certificate.notAfter * 1000 < now) return t('documentPreview', 'certExpired');
  if (certificate.notBefore * 1000 > now) return t('documentPreview', 'certNotYetValid');
  return undefined;
}

function certificateCard(certificate: Certificate): m.Children {
  const warning = validity(certificate, Date.now());
  const date = (seconds: number): string => formatDateTime(new Date(seconds * 1000));
  return m('section.fm-document-card', [
    m('h3', certificate.subject),
    warning === undefined ? undefined : m('p.fm-document-warning', warning),
    m('dl.fm-document-facts', [
      fact(t('documentPreview', 'certSubject'), certificate.subject),
      fact(
        t('documentPreview', 'certIssuer'),
        certificate.selfIssued
          ? `${certificate.issuer} (${t('documentPreview', 'certSelfIssued')})`
          : certificate.issuer,
      ),
      fact(t('documentPreview', 'certValidFrom'), date(certificate.notBefore)),
      fact(t('documentPreview', 'certValidUntil'), date(certificate.notAfter)),
      certificate.subjectAltNames.length === 0
        ? undefined
        : fact(
            t('documentPreview', 'certNames'),
            certificate.subjectAltNames.map((name) => m('div', name)),
          ),
      fact(
        t('documentPreview', 'certKey'),
        certificate.keyBits == null
          ? certificate.keyAlgorithm
          : `${certificate.keyAlgorithm}, ${certificate.keyBits} bit`,
      ),
      fact(t('documentPreview', 'certSignature'), certificate.signatureAlgorithm),
      fact(t('documentPreview', 'certSerial'), certificate.serial),
      fact(
        t('documentPreview', 'certAuthority'),
        t('documentPreview', certificate.isCa ? 'yes' : 'no'),
      ),
      fact(t('documentPreview', 'certFingerprint'), m('code', certificate.sha256)),
    ]),
  ]);
}

export const CertificateView: FactoryComponent<CertificateViewAttrs> = () => {
  let password = '';
  return {
    view: ({ attrs: { file, onUnlock } }) => {
      if (file.password !== 'notNeeded') {
        return m(
          'form.fm-certificate-unlock',
          {
            onsubmit: (event: SubmitEvent) => {
              event.preventDefault();
              const given = password;
              password = '';
              onUnlock(given);
            },
          },
          [
            m('p', t('documentPreview', 'certLocked')),
            file.password === 'rejected'
              ? m('p.fm-document-warning', t('documentPreview', 'certWrongPassword'))
              : undefined,
            m('input[type=password][autocomplete=off]', {
              'aria-label': t('documentPreview', 'certPassword'),
              placeholder: t('documentPreview', 'certPassword'),
              value: password,
              oncreate: ({ dom }) => (dom as HTMLInputElement).focus(),
              oninput: (event: Event) => {
                password = (event.target as HTMLInputElement).value;
              },
              // Typed characters are the password, not application shortcuts.
              onkeydown: (event: KeyboardEvent) => {
                if (event.key !== 'Escape') event.stopPropagation();
              },
            }),
            m('button[type=submit].btn', t('documentPreview', 'certUnlock')),
          ],
        );
      }
      return [
        file.hasPrivateKey
          ? m('p.fm-document-note', t('documentPreview', 'certPrivateKeyHidden'))
          : undefined,
        file.certificates.length === 0
          ? m('p.fm-document-note', t('documentPreview', 'certNone'))
          : file.certificates.map(certificateCard),
        file.truncated ? m('p.fm-document-note', t('documentPreview', 'truncated')) : undefined,
      ];
    },
  };
};
