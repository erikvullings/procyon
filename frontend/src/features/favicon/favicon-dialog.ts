/** "Convert to favicon…" (task 0569): name the app, write the set, copy the HTML. */
import m, { type FactoryComponent } from 'mithril';

import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import { pathFromUri } from '../workspace/workspace-layout';
import type { FaviconController } from './favicon-controller';

export interface FaviconDialogAttrs {
  readonly controller: FaviconController | undefined;
  readonly onClose: () => void;
  readonly notify: (message: string) => void;
}

function body(controller: FaviconController): m.Children {
  const { status, appName } = controller.state;
  if (status.kind === 'done') {
    return [
      m('p', t('favicon', 'done', { path: pathFromUri(status.folder.uri) })),
      m('textarea.browser-default.fm-favicon-html', {
        readonly: true,
        rows: 6,
        style: 'width: 100%; font-family: monospace',
        'aria-label': t('favicon', 'html'),
        value: status.html,
      }),
    ];
  }
  return [
    m('p', controller.request.name),
    m('label.fm-create-directory-field', [
      m('span', t('favicon', 'appName')),
      m('input.browser-default', {
        value: appName,
        oninput: (event: Event) => {
          controller.state.appName = (event.currentTarget as HTMLInputElement).value;
        },
      }),
    ]),
    status.kind === 'exists' ? m('p', { role: 'alert' }, t('favicon', 'exists')) : undefined,
    status.kind === 'failed' ? m('p', { role: 'alert' }, status.message) : undefined,
  ];
}

export const FaviconDialog: FactoryComponent<FaviconDialogAttrs> = () => ({
  view: ({ attrs }) => {
    const { controller } = attrs;
    const status = controller?.state.status;
    const copy = (html: string) => {
      void navigator.clipboard?.writeText(html).then(
        () => attrs.notify(t('favicon', 'copied')),
        () => attrs.notify(t('tools', 'copyFailed')),
      );
    };
    // Writing cannot be stopped halfway, so the dialog stays until it has answered.
    const dismiss = () => {
      if (controller?.state.status.kind !== 'working') attrs.onClose();
    };
    const close = {
      label: t('button', 'cancel'),
      disabled: status?.kind === 'working',
      onclick: dismiss,
    };
    return m(LazyModalPanel, {
      title: t('favicon', 'title'),
      className: 'fm-dense-modal',
      description: controller === undefined ? undefined : body(controller),
      isOpen: controller !== undefined,
      closeOnEsc: true,
      onToggle: (open: boolean) => {
        if (!open) dismiss();
      },
      buttons:
        status?.kind === 'done'
          ? [
              { label: t('button', 'close'), onclick: attrs.onClose },
              { label: t('favicon', 'copyHtml'), onclick: () => copy(status.html) },
            ]
          : status?.kind === 'exists'
            ? [
                close,
                { label: t('favicon', 'replace'), onclick: () => void controller?.run('replace') },
                {
                  label: t('favicon', 'keepBoth'),
                  onclick: () => void controller?.run('keepBoth'),
                },
              ]
            : [
                close,
                {
                  label: t('favicon', 'create'),
                  disabled: status?.kind === 'working',
                  onclick: () => void controller?.run(),
                },
              ],
    });
  },
});
