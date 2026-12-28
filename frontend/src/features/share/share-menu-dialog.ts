import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import type { ShareOption } from './share-options';

export interface ShareMenuRequest {
  readonly options: readonly ShareOption[];
  readonly choose: (option: ShareOption) => void;
}

export interface ShareMenuDialogAttrs {
  readonly request: ShareMenuRequest | undefined;
  readonly onCancel: () => void;
}

export const ShareMenuDialog: FactoryComponent<ShareMenuDialogAttrs> = () => ({
  view: ({ attrs }) =>
    m(LazyModalPanel, {
      title: t('share', 'title'),
      className: 'fm-dense-modal',
      description:
        attrs.request === undefined
          ? undefined
          : m(
              'div',
              attrs.request.options.map((option) =>
                m(
                  'p',
                  { key: option },
                  m(
                    'button.btn-flat',
                    { type: 'button', onclick: () => attrs.request?.choose(option) },
                    t('share', option),
                  ),
                ),
              ),
            ),
      isOpen: attrs.request !== undefined,
      closeOnEsc: true,
      onToggle: (open: boolean) => {
        if (!open) attrs.onCancel();
      },
      buttons: [{ label: t('button', 'close'), onclick: attrs.onCancel }],
    }),
});
