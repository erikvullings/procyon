import m, { type FactoryComponent } from 'mithril';
import type { EncryptedFolderClient } from '../../api/client/encrypted-folder-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import type { EncryptedFolders, Location } from '../../models';
import '../vault/vault.css';
import './encrypted-folders.css';

const MIN_PASSPHRASE = 8;

export interface EncryptedFolderTarget {
  /** The folder the active pane shows. */
  readonly location: Location;
  /** Whether it lists a `vault.cryptomator` file. */
  readonly holdsVault: boolean;
}

export interface EncryptedFolderDialogAttrs {
  readonly open: boolean;
  readonly client: EncryptedFolderClient;
  /** Read when the dialog opens. */
  readonly target: () => EncryptedFolderTarget | undefined;
  readonly navigate: (location: Location) => void;
  readonly onClose: () => void;
}

interface Fields {
  passphrase: string;
  repeat: string;
  current: string;
  recoveryKey: string;
  remember: boolean;
}

const emptyFields = (): Fields => ({
  passphrase: '',
  repeat: '',
  current: '',
  recoveryKey: '',
  remember: false,
});

/** Opens, creates and locks the Cryptomator vault of the active pane's folder (task 0535). */
export const EncryptedFolderDialog: FactoryComponent<EncryptedFolderDialogAttrs> = () => {
  let attrs: EncryptedFolderDialogAttrs;
  let wasOpen = false;
  let target: EncryptedFolderTarget | undefined;
  let folders: EncryptedFolders | undefined;
  let fields = emptyFields();
  let changing = false;
  let busy = false;
  let error: string | undefined;
  let notice: string | undefined;
  let created: { location: Location; recoveryKey: string } | undefined;

  async function run(action: () => Promise<void>): Promise<void> {
    if (busy) return;
    busy = true;
    error = undefined;
    notice = undefined;
    try {
      await action();
    } catch (caught) {
      error = errorText(caught);
    }
    busy = false;
    m.redraw();
  }

  function sync(next: EncryptedFolderDialogAttrs): void {
    attrs = next;
    if (next.open === wasOpen) return;
    wasOpen = next.open;
    // Nothing typed or shown survives closing the dialog.
    fields = emptyFields();
    changing = false;
    error = undefined;
    notice = undefined;
    created = undefined;
    folders = undefined;
    target = next.open ? next.target() : undefined;
    if (next.open) {
      void run(async () => {
        folders = await attrs.client.getEncryptedFolders();
        // Unlocking without the box ticked forgets the keys, so it starts as things are.
        fields.remember = folders.remembered.includes(target?.location.uri ?? '');
      });
    }
  }

  function finish(location: Location): void {
    attrs.navigate(location);
    attrs.onClose();
  }

  /** The new passphrase, when it is long enough and typed twice. */
  function chosenPassphrase(): string | undefined {
    if (fields.passphrase.length < MIN_PASSPHRASE) {
      error = t('encryptedFolder', 'tooShort', MIN_PASSPHRASE);
      return undefined;
    }
    if (fields.passphrase !== fields.repeat) {
      error = t('encryptedFolder', 'mismatch');
      return undefined;
    }
    return fields.passphrase;
  }

  function secret(
    name: 'passphrase' | 'repeat' | 'current' | 'recoveryKey',
    label: string,
  ): m.Children {
    return m('label.fm-vault-field', [
      m('span', label),
      m('input', {
        type: name === 'recoveryKey' ? 'text' : 'password',
        name,
        autocomplete: 'off',
        spellcheck: false,
        value: fields[name],
        oninput: (event: Event) => {
          fields[name] = (event.target as HTMLInputElement).value;
        },
      }),
    ]);
  }

  function rememberBox(): m.Children {
    return m('label.fm-vault-check', [
      m('input[type=checkbox]', {
        checked: fields.remember,
        onchange: (event: Event) => {
          fields.remember = (event.target as HTMLInputElement).checked;
        },
      }),
      m('span', t('encryptedFolder', 'remember')),
    ]);
  }

  function form(submit: () => void, children: m.Children): m.Children {
    return m(
      'form.fm-vault-form',
      {
        onsubmit: (event: Event) => {
          event.preventDefault();
          submit();
        },
      },
      children,
    );
  }

  function submitButton(label: string): m.Children {
    return m('button.btn-flat.fm-vault-text', { type: 'submit', disabled: busy }, label);
  }

  function renderRecoveryKey(done: { location: Location; recoveryKey: string }): m.Children {
    return m('.fm-vault-form', [
      m('p', t('encryptedFolder', 'recoveryHint')),
      m('code.fm-vault-value', done.recoveryKey),
      m(
        'button.btn-flat.fm-vault-text',
        { type: 'button', onclick: () => finish(done.location) },
        t('encryptedFolder', 'recoverySaved'),
      ),
    ]);
  }

  function renderInside(location: Location): m.Children {
    const open = folders?.unlocked.find((vault) => location.uri.startsWith(vault.location.uri));
    return m('.fm-vault-form', [
      m('p', t('encryptedFolder', 'open')),
      open === undefined ? undefined : m('p.fm-vault-muted', open.folder.uri),
      m(
        'button.btn-flat.fm-vault-text',
        {
          type: 'button',
          disabled: busy,
          onclick: () =>
            void run(async () => {
              await attrs.client.lockEncryptedFolder(location);
              if (open !== undefined) finish(open.folder);
              else attrs.onClose();
            }),
        },
        t('encryptedFolder', 'lock'),
      ),
    ]);
  }

  function renderUnlock(folder: Location): m.Children {
    const remembered = folders?.remembered.includes(folder.uri) === true;
    const unlock = (passphrase: string | undefined) =>
      void run(async () => {
        const opened = await attrs.client.unlockEncryptedFolder(
          folder,
          passphrase,
          fields.remember,
        );
        finish(opened.location);
      });
    return [
      form(
        () => unlock(fields.passphrase),
        [
          secret('passphrase', t('encryptedFolder', 'passphrase')),
          rememberBox(),
          submitButton(t('encryptedFolder', 'unlock')),
        ],
      ),
      remembered
        ? m(
            'button.btn-flat.fm-vault-text',
            { type: 'button', disabled: busy, onclick: () => unlock(undefined) },
            t('encryptedFolder', 'unlockRemembered'),
          )
        : undefined,
      m(
        'button.btn-flat.fm-vault-text',
        {
          type: 'button',
          onclick: () => {
            changing = true;
            fields = emptyFields();
            error = undefined;
          },
        },
        t('encryptedFolder', 'changePassphrase'),
      ),
    ];
  }

  function renderChange(folder: Location): m.Children {
    const change = () => {
      const next = chosenPassphrase();
      if (next === undefined) return;
      const proof =
        fields.recoveryKey.trim() === ''
          ? { current: fields.current }
          : { recoveryKey: fields.recoveryKey };
      void run(async () => {
        await attrs.client.changeEncryptedFolderPassphrase(folder, proof, next);
        changing = false;
        fields = emptyFields();
        notice = t('encryptedFolder', 'changed');
      });
    };
    return form(change, [
      secret('current', t('encryptedFolder', 'currentPassphrase')),
      secret('recoveryKey', t('encryptedFolder', 'orRecoveryKey')),
      secret('passphrase', t('encryptedFolder', 'newPassphrase')),
      secret('repeat', t('encryptedFolder', 'repeatPassphrase')),
      submitButton(t('encryptedFolder', 'changePassphrase')),
    ]);
  }

  function renderCreate(folder: Location): m.Children {
    const create = () => {
      const passphrase = chosenPassphrase();
      if (passphrase === undefined) return;
      void run(async () => {
        created = await attrs.client.createEncryptedFolder(folder, passphrase, fields.remember);
        fields = emptyFields();
      });
    };
    return form(create, [
      m('p', t('encryptedFolder', 'createHint')),
      m('p.fm-vault-muted', folder.uri),
      secret('passphrase', t('encryptedFolder', 'newPassphrase')),
      secret('repeat', t('encryptedFolder', 'repeatPassphrase')),
      rememberBox(),
      submitButton(t('encryptedFolder', 'create')),
    ]);
  }

  function renderIdle(current: EncryptedFolders): m.Children {
    return m('label.fm-vault-idle', [
      m('span', t('encryptedFolder', 'idleMinutes')),
      m('input', {
        type: 'number',
        min: 1,
        max: 240,
        value: current.idleMinutes,
        onchange: (event: Event) => {
          const minutes = Number((event.target as HTMLInputElement).value);
          if (!Number.isInteger(minutes) || minutes < 1 || minutes > 240) return;
          void run(async () => {
            folders = await attrs.client.setEncryptedFolderIdleMinutes(minutes);
          });
        },
      }),
    ]);
  }

  function renderBody(): m.Children {
    if (folders === undefined) return undefined;
    if (created !== undefined) return renderRecoveryKey(created);
    if (target === undefined) return m('p', t('encryptedFolder', 'noFolder'));
    const { location, holdsVault } = target;
    return [
      location.providerId === 'vault'
        ? renderInside(location)
        : !holdsVault
          ? renderCreate(location)
          : changing
            ? renderChange(location)
            : renderUnlock(location),
      renderIdle(folders),
    ];
  }

  return {
    oninit: ({ attrs: next }) => sync(next),
    onbeforeupdate: ({ attrs: next }) => {
      sync(next);
    },
    view: () =>
      m(LazyModalPanel, {
        id: 'encrypted-folder-dialog',
        isOpen: attrs.open,
        title: t('encryptedFolder', 'title'),
        closeOnEsc: true,
        onClose: attrs.onClose,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        description: m('.fm-vault', [
          renderBody(),
          notice === undefined ? undefined : m('p', { role: 'status' }, notice),
          error === undefined ? undefined : m('p.fm-vault-error', { role: 'alert' }, error),
        ]),
        buttons: [{ label: t('button', 'close'), onclick: attrs.onClose }],
      }),
  };
};
