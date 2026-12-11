import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';

export interface DownloadProgressDialogAttrs {
  readonly open: boolean;
  readonly completed: number;
  readonly count: number;
  readonly onCancel: () => void;
}

/** Progress of a large cloud download, with Cancel (task 0164, phase 3). */
export const DownloadProgressDialog: FactoryComponent<DownloadProgressDialogAttrs> = () => ({
  view: ({ attrs }) =>
    m(LazyModalPanel, {
      className: 'fm-dense-modal fm-download-progress-modal',
      title: t('action', 'downloadProgressTitle'),
      description: m(
        'p',
        t('action', 'downloadProgressMessage', { completed: attrs.completed, count: attrs.count }),
      ),
      isOpen: attrs.open,
      closeOnEsc: false,
      onToggle: (open: boolean) => {
        if (!open) attrs.onCancel();
      },
      buttons: [
        {
          label: t('button', 'cancel'),
          onclick: attrs.onCancel,
          className: 'fm-download-progress-cancel',
        },
      ],
    }),
});
