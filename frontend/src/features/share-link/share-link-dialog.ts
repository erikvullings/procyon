import m, { type FactoryComponent } from 'mithril';
import { Select } from 'mithril-materialized';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import { expiryInstant, type ShareLinkDialogRequest } from './share-link-actions';

type Kind = 'view' | 'edit';
type Scope = 'organization' | 'anonymous';

export interface ShareLinkDialogAttrs {
  readonly request: ShareLinkDialogRequest | undefined;
  readonly client: Pick<WorkspaceClient, 'createShareLink'>;
  /** Puts the finished link on the clipboard. */
  readonly onCopy: (url: string) => void;
  readonly onClose: () => void;
}

/**
 * "Copy share link": picks what the link allows, who may use it and when it expires, asks the
 * service for it and copies it. Nothing about the link is kept after the dialog closes.
 */
export const ShareLinkDialog: FactoryComponent<ShareLinkDialogAttrs> = () => {
  let kind: Kind = 'view';
  let scope: Scope = 'organization';
  let expiry = '';
  let busy = false;
  let url: string | undefined;
  let failure: string | undefined;
  let shownFor: string | undefined;

  function create(attrs: ShareLinkDialogAttrs): void {
    const request = attrs.request;
    if (request === undefined || busy) return;
    busy = true;
    failure = undefined;
    url = undefined;
    const expiresAt = expiryInstant(expiry);
    attrs.client
      .createShareLink({
        location: request.location,
        kind,
        scope,
        ...(expiresAt === undefined ? {} : { expiresAt }),
      })
      .then((link) => {
        url = link.url;
        attrs.onCopy(link.url);
      })
      .catch((error: unknown) => {
        failure = t('shareLink', 'failed', { message: errorText(error) });
      })
      .finally(() => {
        busy = false;
        m.redraw();
      });
  }

  return {
    view: ({ attrs }) => {
      const key = attrs.request?.location.uri;
      if (key !== shownFor) {
        shownFor = key;
        kind = 'view';
        scope = 'organization';
        expiry = '';
        url = undefined;
        failure = undefined;
        busy = false;
      }
      return m(LazyModalPanel, {
        title: t('shareLink', 'title'),
        className: 'fm-dense-modal',
        description:
          attrs.request === undefined
            ? undefined
            : m('.fm-share-link', [
                m('p', attrs.request.name),
                m(Select<Kind>, {
                  label: t('shareLink', 'kind'),
                  options: [
                    { id: 'view', label: t('shareLink', 'kindView') },
                    { id: 'edit', label: t('shareLink', 'kindEdit') },
                  ],
                  checkedId: kind,
                  onchange: (value: Kind[]) => {
                    kind = value[0] ?? kind;
                  },
                }),
                m(Select<Scope>, {
                  label: t('shareLink', 'scope'),
                  options: [
                    { id: 'organization', label: t('shareLink', 'scopeOrganization') },
                    { id: 'anonymous', label: t('shareLink', 'scopeAnonymous') },
                  ],
                  checkedId: scope,
                  onchange: (value: Scope[]) => {
                    scope = value[0] ?? scope;
                  },
                }),
                m('.fm-share-link-expiry', [
                  m('label', { for: 'share-link-expiry' }, t('shareLink', 'expiry')),
                  m('input#share-link-expiry.browser-default', {
                    type: 'date',
                    value: expiry,
                    oninput: (event: InputEvent) => {
                      expiry = (event.currentTarget as HTMLInputElement).value;
                    },
                  }),
                ]),
                failure === undefined ? undefined : m('p.fm-error', { role: 'alert' }, failure),
                url === undefined
                  ? undefined
                  : m('p', { role: 'status' }, [
                      t('shareLink', 'copied'),
                      ' ',
                      m('code.fm-share-link-url', url),
                    ]),
              ]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        buttons: [
          { label: t('button', 'close'), onclick: attrs.onClose },
          {
            label: t('shareLink', 'create'),
            onclick: () => create(attrs),
            disabled: busy,
          },
        ],
      });
    },
  };
};
