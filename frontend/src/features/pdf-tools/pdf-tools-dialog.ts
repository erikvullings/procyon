import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { t } from '../../i18n';
import type { Location, PdfEdit } from '../../models';
import type { PdfRun } from './pdf-password-retry';
import {
  DEFAULT_PDF_FORM,
  moveUp,
  type PdfForm,
  type PdfToolsAction,
  pdfEditOf,
} from './pdf-tools-form';

export interface PdfToolsRequest {
  readonly files: readonly { readonly location: Location; readonly name: string }[];
  readonly actions: readonly PdfToolsAction[];
  /** What the form starts from; its defaults otherwise. */
  readonly form?: PdfForm;
  /** Set when an earlier run could not open these files. */
  readonly needsPassword?: boolean;
}

export interface PdfToolsDialogAttrs {
  readonly request: PdfToolsRequest | undefined;
  /** `run.files` is in the order chosen in the dialog. */
  readonly onRun: (run: PdfRun, edit: PdfEdit) => void;
  readonly onCancel: () => void;
}

/** "PDF tools" (task 0537). Results are new files beside the originals. */
export const PdfToolsDialog: FactoryComponent<PdfToolsDialogAttrs> = () => {
  let form: PdfForm = DEFAULT_PDF_FORM;
  let files: PdfToolsRequest['files'] = [];
  let shown: PdfToolsRequest | undefined;

  const set = (patch: Partial<PdfForm>): void => {
    form = { ...form, ...patch };
  };

  function choose<K extends keyof PdfForm>(
    key: K,
    label: string,
    options: readonly (readonly [PdfForm[K], string])[],
  ): m.Vnode {
    return m('label.fm-create-directory-field', [
      m('span', label),
      m(
        'select.browser-default',
        {
          onchange: (event: Event) => {
            const chosen = (event.currentTarget as HTMLSelectElement).selectedIndex;
            const option = options[chosen];
            if (option !== undefined) set({ [key]: option[0] });
          },
        },
        options.map(([value, text]) =>
          m('option', { value: String(value), selected: value === form[key] }, text),
        ),
      ),
    ]);
  }

  function text(
    label: string,
    value: string,
    onInput: (value: string) => void,
    type = 'text',
  ): m.Vnode {
    return m('label.fm-create-directory-field', [
      m('span', label),
      m('input.browser-default', {
        type,
        value,
        oninput: (event: Event) => onInput((event.currentTarget as HTMLInputElement).value),
      }),
    ]);
  }

  function options(): m.Children {
    const pages = (label: string): m.Vnode =>
      text(label, form.pages, (value) => set({ pages: value }));
    switch (form.action) {
      case 'split':
        return [
          choose('splitBy', t('pdfTools', 'splitBy'), [
            ['size', t('pdfTools', 'splitBySize')],
            ['ranges', t('pdfTools', 'splitByRanges')],
          ]),
          form.splitBy === 'size'
            ? text(t('pdfTools', 'pagesPerPart'), form.every, (every) => set({ every }), 'number')
            : pages(t('pdfTools', 'ranges')),
          text(t('pdfTools', 'nameTemplate'), form.nameTemplate, (nameTemplate) =>
            set({ nameTemplate }),
          ),
          files.length > 1 ? m('p.fm-geo-hint', t('pdfTools', 'nameTemplateSeveral')) : undefined,
        ];
      case 'extract':
      case 'delete':
        return pages(t('pdfTools', 'ranges'));
      case 'rotate':
        return [
          choose('degrees', t('pdfTools', 'turn'), [
            [90, t('imageBatch', 'clockwise')],
            [270, t('imageBatch', 'anticlockwise')],
            [180, t('imageBatch', 'half')],
          ]),
          pages(t('pdfTools', 'rangesOrAll')),
        ];
      case 'compress':
        return choose('compression', t('pdfTools', 'compression'), [
          ['screen', t('pdfTools', 'screen')],
          ['email', t('pdfTools', 'email')],
          ['print', t('pdfTools', 'print')],
        ]);
      case 'merge':
      case 'imagesToPdf':
        return [
          m(
            'ol.fm-pdf-order',
            files.map((file, index) =>
              m('li', { key: file.location.uri }, [
                m('span', file.name),
                m(
                  'button.btn-flat',
                  {
                    type: 'button',
                    disabled: index === 0,
                    'aria-label': t('pdfTools', 'moveUp', { name: file.name }),
                    onclick: () => {
                      files = moveUp(files, index);
                    },
                  },
                  '↑',
                ),
              ]),
            ),
          ),
          form.action === 'imagesToPdf'
            ? choose('pageSize', t('pdfTools', 'pageSize'), [
                ['a4', 'A4'],
                ['letter', 'Letter'],
                ['fit', t('pdfTools', 'fit')],
              ])
            : undefined,
          text(t('pdfTools', 'name'), form.name, (name) => set({ name })),
        ];
    }
  }

  return {
    view: ({ attrs }) => {
      if (attrs.request !== shown) {
        shown = attrs.request;
        files = attrs.request?.files ?? [];
        const first = attrs.request?.actions[0];
        if (first !== undefined)
          form = attrs.request?.form ?? { ...DEFAULT_PDF_FORM, action: first };
      }
      const needsPassword = attrs.request?.needsPassword === true;
      const edit =
        needsPassword && form.password === '' ? undefined : pdfEditOf(form, files.length);
      return m(LazyModalPanel, {
        title: t('pdfTools', 'title'),
        className: 'fm-dense-modal',
        description:
          attrs.request === undefined
            ? undefined
            : m('.fm-pdf-tools', [
                m('p', t('pdfTools', 'files', files.length)),
                needsPassword
                  ? m('p[role=alert]', [
                      t('pdfTools', 'passwordNeeded'),
                      ' ',
                      files.map((file) => file.name).join(', '),
                    ])
                  : undefined,
                choose(
                  'action',
                  t('pdfTools', 'actionLabel'),
                  attrs.request.actions.map((action) => [action, t('pdfTools', action)] as const),
                ),
                options(),
                form.action === 'imagesToPdf'
                  ? undefined
                  : [
                      text(
                        t('pdfTools', 'password'),
                        form.password,
                        (password) => set({ password }),
                        'password',
                      ),
                      form.password === ''
                        ? undefined
                        : tickBox({
                            className: 'fm-image-edit-check',
                            checked: form.removeProtection,
                            onToggle: (removeProtection) => set({ removeProtection }),
                            label: t('pdfTools', 'removeProtection'),
                          }),
                    ],
                m('p.fm-geo-hint', t('imageBatch', 'newFiles')),
              ]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onCancel();
        },
        buttons: [
          { label: t('button', 'cancel'), onclick: attrs.onCancel },
          {
            label: t('imageBatch', 'run'),
            disabled: edit === undefined,
            onclick: () => {
              if (edit !== undefined) {
                attrs.onRun({ files, form }, edit);
              }
            },
          },
        ],
      });
    },
  };
};
