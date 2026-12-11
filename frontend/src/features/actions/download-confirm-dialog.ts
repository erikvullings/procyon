import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import { formatBytes } from '../chat/chat-context';

export interface DownloadConfirmDialogAttrs {
  readonly open: boolean;
  readonly count: number;
  readonly totalBytes: number;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
}

/** Asks before fetching a large selection of cloud placeholders (task 0164, phase 2). */
export const DownloadConfirmDialog: FactoryComponent<DownloadConfirmDialogAttrs> = () => ({
  view: ({ attrs }) =>
    m(LazyModalPanel, {
      className: 'fm-dense-modal fm-download-confirm-modal',
      title: t('action', 'downloadConfirmTitle'),
      description: m(
        'p',
        t('action', 'downloadConfirmMessage', {
          count: attrs.count,
          size: formatBytes(attrs.totalBytes),
        }),
      ),
      isOpen: attrs.open,
      closeOnEsc: true,
      onToggle: (open: boolean) => {
        if (!open) attrs.onCancel();
      },
      buttons: [
        {
          label: t('button', 'cancel'),
          onclick: attrs.onCancel,
          className: 'fm-download-confirm-cancel',
        },
        {
          label: t('action', 'downloadConfirmAction'),
          onclick: attrs.onConfirm,
          className: 'fm-download-confirm-accept',
        },
      ],
    }),
});
