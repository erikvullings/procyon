import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { t } from '../../i18n';
import type { PdfEdit, PdfPageEdit } from '../../models';
import { defaultSaveName, saveEditOf } from './save-as';

export interface SavePagesDialogAttrs {
  /** Name of the file being edited. */
  readonly source: string;
  readonly arrangement: readonly PdfPageEdit[];
  readonly encrypted: boolean;
  /** The password the file was opened with. */
  readonly password?: string;
  readonly onSave: (edit: PdfEdit) => void;
  readonly onCancel: () => void;
}

/** "Save as…" for the pages arranged in the strip. Mount it only while it is open. */
export const SavePagesDialog: FactoryComponent<SavePagesDialogAttrs> = (initial) => {
  let name = defaultSaveName(initial.attrs.source);
  let removeProtection = false;

  return {
    view: ({ attrs }) => {
      const edit = saveEditOf({
        arrangement: attrs.arrangement,
        name,
        ...(attrs.password === undefined ? {} : { password: attrs.password }),
        removeProtection,
      });
      return m(LazyModalPanel, {
        title: t('pdfPages', 'saveTitle'),
        className: 'fm-dense-modal',
        isOpen: true,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onCancel();
        },
        description: m('.fm-pdf-tools', [
          m('label.fm-create-directory-field', [
            m('span', t('pdfPages', 'fileName')),
            m('input.browser-default', {
              type: 'text',
              value: name,
              oninput: (event: Event) => {
                name = (event.currentTarget as HTMLInputElement).value;
              },
            }),
          ]),
          attrs.encrypted
            ? [
                m('p', t('pdfPages', 'keepsProtection')),
                tickBox({
                  className: 'fm-image-edit-check',
                  checked: removeProtection,
                  onToggle: (checked) => {
                    removeProtection = checked;
                  },
                  label: t('pdfTools', 'removeProtection'),
                }),
              ]
            : undefined,
          m('p.fm-geo-hint', t('pdfPages', 'newFile')),
        ]),
        buttons: [
          { label: t('button', 'cancel'), onclick: attrs.onCancel },
          {
            label: t('pdfPages', 'save'),
            disabled: edit === undefined,
            onclick: () => {
              if (edit !== undefined) attrs.onSave(edit);
            },
          },
        ],
      });
    },
  };
};
