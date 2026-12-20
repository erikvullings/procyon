import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';

export interface TransferConfirmDialogAttrs {
  readonly open: boolean;
  readonly message: string;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
}

/** Asks before saving a large download to the person's computer (task 0527). */
export const TransferConfirmDialog: FactoryComponent<TransferConfirmDialogAttrs> = () => ({
  view: ({ attrs }) =>
    m(LazyModalPanel, {
      className: 'fm-dense-modal fm-transfer-confirm-modal',
      title: t('browserTransfer', 'confirmTitle'),
      description: m('p', attrs.message),
      isOpen: attrs.open,
      closeOnEsc: true,
      onToggle: (open: boolean) => {
        if (!open) attrs.onCancel();
      },
      buttons: [
        {
          label: t('button', 'cancel'),
          onclick: attrs.onCancel,
          className: 'fm-transfer-confirm-cancel',
        },
        {
          label: t('browserTransfer', 'confirmAction'),
          onclick: attrs.onConfirm,
          className: 'fm-transfer-confirm-accept',
        },
      ],
    }),
});
