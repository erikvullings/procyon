import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';

/** Asks for the password of a protected PDF. The password goes to the viewer and nowhere else. */
export const PdfLock: FactoryComponent<{
  readonly wrongPassword: boolean;
  readonly onUnlock: (password: string) => void;
}> = () => {
  let password = '';
  return {
    view: ({ attrs }) =>
      m(
        'form.fm-file-viewer-body.fm-pdf-lock',
        {
          onsubmit: (event: Event) => {
            event.preventDefault();
            if (password !== '') attrs.onUnlock(password);
          },
        },
        [
          m('p', t('pdfPages', 'locked')),
          attrs.wrongPassword ? m('p[role=alert]', t('pdfPages', 'wrongPassword')) : undefined,
          m('label.fm-create-directory-field', [
            m('span', t('pdfPages', 'password')),
            m('input.browser-default', {
              type: 'password',
              value: password,
              oninput: (event: Event) => {
                password = (event.currentTarget as HTMLInputElement).value;
              },
            }),
          ]),
          m('button.btn-flat', { type: 'submit' }, t('pdfPages', 'unlock')),
        ],
      ),
  };
};
