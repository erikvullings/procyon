/** The git dialogs on files (task 0526): confirm a discard, commit, and a file's history. */
import m, { type FactoryComponent } from 'mithril';

import type { FileManagerClient } from '../../api/client/file-manager-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { errorText, t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import type { GitLogEntry, GitStagedResult } from '../../models';
import type { GitRequest } from './git-actions';
import './git.css';

export interface GitFileDialogAttrs {
  readonly request: GitRequest | undefined;
  readonly client: Pick<FileManagerClient, 'gitStaged' | 'gitFileHistory'>;
  readonly onDiscard: () => void;
  readonly onCommit: (message: string, amend: boolean) => void;
  readonly onShowCommit: (commit: GitLogEntry) => void;
  readonly onClose: () => void;
}

export const GitFileDialog: FactoryComponent<GitFileDialogAttrs> = () => {
  let loaded: GitRequest | undefined;
  let staged: GitStagedResult | undefined;
  let commits: readonly GitLogEntry[] | undefined;
  let failure: string | undefined;
  let message = '';
  let amend = false;

  function load(attrs: GitFileDialogAttrs): void {
    const request = attrs.request;
    if (request === loaded) return;
    loaded = request;
    staged = undefined;
    commits = undefined;
    failure = undefined;
    message = '';
    amend = false;
    if (request === undefined || request.type === 'discard') return;
    // An answer for a dialog that has since closed is dropped.
    const answer = <T>(pending: Promise<T>, use: (value: T) => void): void => {
      void pending.then(
        (value) => {
          if (loaded !== request) return;
          use(value);
          m.redraw();
        },
        (error: unknown) => {
          if (loaded !== request) return;
          failure = errorText(error);
          m.redraw();
        },
      );
    };
    if (request.type === 'commit') {
      answer(attrs.client.gitStaged({ location: request.location }), (value) => {
        staged = value;
      });
    } else {
      answer(attrs.client.gitFileHistory({ location: request.location }), (value) => {
        commits = value.commits;
      });
    }
  }

  function commitBox(): m.Children {
    if (staged === undefined) return m('p', { role: 'status' }, t('gitFiles', 'loading'));
    return m('.fm-git-commit', [
      staged.files.length === 0
        ? m('p', t('gitFiles', 'nothingStaged'))
        : m(
            'ul.fm-git-list',
            staged.files.map((file) =>
              m('li', { key: file.path }, [
                m('span.fm-git-kind', t('gitFiles', `kind_${file.kind}`)),
                m('span', file.path),
              ]),
            ),
          ),
      m('label.fm-create-directory-field', [
        m('span', t('gitFiles', 'message')),
        m('textarea.browser-default.fm-git-message', {
          rows: 5,
          value: message,
          oninput: (event: InputEvent) => {
            message = (event.currentTarget as HTMLTextAreaElement).value;
          },
        }),
      ]),
      staged.headMessage === undefined || staged.headMessage === null
        ? undefined
        : tickBox({
            className: 'fm-image-edit-check',
            checked: amend,
            onToggle: (checked) => {
              amend = checked;
              const previous = staged?.headMessage ?? '';
              if (checked && message === '') message = previous;
              else if (!checked && message === previous) message = '';
            },
            label: t('gitFiles', 'amend'),
          }),
    ]);
  }

  function history(attrs: GitFileDialogAttrs): m.Children {
    if (commits === undefined) return m('p', { role: 'status' }, t('gitFiles', 'loading'));
    if (commits.length === 0) return m('p', t('gitFiles', 'noHistory'));
    return m(
      'ul.fm-git-list',
      commits.map((commit) =>
        m('li', { key: commit.commitId }, [
          m('.fm-git-commit-text', [
            m('span', commit.summary),
            m(
              'small',
              t('viewer', 'gitHistoryMeta', {
                author: commit.authorName,
                date: formatDateTime(commit.committedAt),
                shortId: commit.shortId,
              }),
            ),
          ]),
          m(
            'button.btn-flat',
            { type: 'button', onclick: () => attrs.onShowCommit(commit) },
            t('gitFiles', 'showChanges'),
          ),
        ]),
      ),
    );
  }

  function title(request: GitRequest | undefined): string {
    if (request?.type === 'discard') return t('gitFiles', 'discardTitle');
    if (request?.type === 'history') return t('gitFiles', 'historyTitle', { name: request.name });
    return t('gitFiles', 'commitTitle', { branch: staged?.branch ?? t('git', 'detached') });
  }

  function body(attrs: GitFileDialogAttrs, request: GitRequest): m.Children {
    if (failure !== undefined) return m('p.fm-field-error', { role: 'alert' }, failure);
    if (request.type === 'discard') {
      return m('p', t('gitFiles', 'discardConfirm', { name: request.name }));
    }
    return request.type === 'commit' ? commitBox() : history(attrs);
  }

  function buttons(attrs: GitFileDialogAttrs, request: GitRequest | undefined) {
    if (request?.type === 'history') {
      return [{ label: t('button', 'close'), onclick: attrs.onClose }];
    }
    const cancel = { label: t('button', 'cancel'), onclick: attrs.onClose };
    if (request?.type === 'discard') {
      return [cancel, { label: t('gitFiles', 'discard'), onclick: attrs.onDiscard }];
    }
    const committable =
      staged !== undefined && message.trim() !== '' && (amend || staged.files.length > 0);
    return [
      cancel,
      {
        label: t('gitFiles', 'commit'),
        disabled: !committable,
        onclick: () => {
          if (committable) attrs.onCommit(message, amend);
        },
      },
    ];
  }

  return {
    view: ({ attrs }) => {
      load(attrs);
      const request = attrs.request;
      return m(LazyModalPanel, {
        title: title(request),
        className: 'fm-dense-modal',
        description: request === undefined ? undefined : body(attrs, request),
        isOpen: request !== undefined,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        buttons: buttons(attrs, request),
      });
    },
  };
};
