/** Headers, body and attachment list of an e-mail file (task 0520). */
import m, { type FactoryComponent } from 'mithril';
import { t } from '../../../i18n';
import { formatBytes, formatDateTime } from '../../../i18n/format';
import type { Location, MailPreview } from '../../../models';
import { inertHtml } from './inert-html';

export interface MailViewAttrs {
  readonly mail: MailPreview;
  readonly attachmentsRoot: Location | undefined;
  readonly onBrowseAttachments?: (root: Location) => void;
}

function header(label: string, value: string | null | undefined): m.Children {
  return value == null || value === '' ? undefined : [m('dt', label), m('dd', value)];
}

/** Sanitised once: redraws would otherwise sanitise it again. */
const Body: FactoryComponent<{ readonly mail: MailPreview }> = ({ attrs: { mail } }) => {
  const html =
    mail.html == null
      ? undefined
      : inertHtml(
          mail.html,
          new Map(),
          new Map(mail.inlineImages.map((image) => [image.contentId, image.dataUri])),
        );
  return {
    view: () => {
      if (html !== undefined)
        return [
          m('p.fm-document-note', t('documentPreview', 'mailRemoteBlocked')),
          m('.fm-mail-body.browser-default', m.trust(html)),
        ];
      return mail.text == null
        ? m('p.fm-document-note', t('documentPreview', 'mailNoText'))
        : m('pre.fm-mail-body', mail.text);
    },
  };
};

export const MailView: FactoryComponent<MailViewAttrs> = () => ({
  view: ({ attrs: { mail, attachmentsRoot, onBrowseAttachments } }) => [
    m('section.fm-document-card', [
      m('h3', mail.subject ?? t('documentPreview', 'mailNoSubject')),
      m('dl.fm-document-facts', [
        header(t('documentPreview', 'mailFrom'), mail.from),
        header(t('documentPreview', 'mailTo'), mail.to),
        header(t('documentPreview', 'mailCc'), mail.cc),
        header(
          t('documentPreview', 'mailDate'),
          mail.date == null ? undefined : formatDateTime(new Date(mail.date * 1000)),
        ),
      ]),
    ]),
    mail.attachments.length === 0
      ? undefined
      : m('section.fm-document-card', [
          m('h3', t('documentPreview', 'mailAttachments')),
          m(
            'ul.fm-mail-attachments',
            mail.attachments.map((attachment) =>
              m('li', `${attachment.name} (${formatBytes(attachment.size)})`),
            ),
          ),
          attachmentsRoot === undefined || onBrowseAttachments === undefined
            ? undefined
            : m(
                'button.btn',
                { type: 'button', onclick: () => onBrowseAttachments(attachmentsRoot) },
                t('documentPreview', 'mailBrowse'),
              ),
        ]),
    mail.truncated ? m('p.fm-document-note', t('documentPreview', 'truncated')) : undefined,
    m(Body, { mail }),
  ],
});
