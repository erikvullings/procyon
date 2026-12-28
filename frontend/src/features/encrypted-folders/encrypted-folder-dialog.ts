import m, { type FactoryComponent } from 'mithril';
import type { EncryptedFolderClient } from '../../api/client/encrypted-folder-client';
import type { VaultClient } from '../../api/client/vault-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import type { EncryptedFolder, EncryptedFolders, Location } from '../../models';
import { toast } from '../../utilities/toast';
import { setVaultFolders } from '../directory-table/entry-icons';
import { parentLocation } from '../navigation/navigation';
import '../vault/vault.css';
import './encrypted-folders.css';
import { RecoveryKeyKeeper } from './recovery-key-keeper';
import { setUnlockedVaults } from './vault-names';

const MIN_PASSPHRASE = 8;

export interface EncryptedFolderTarget {
  /** The folder the active pane shows. */
  readonly location: Location;
  /** The folder under the cursor, preferred when it holds a vault itself. */
  readonly cursorFolder?: Location;
}

export interface EncryptedFolderDialogAttrs {
  readonly open: boolean;
  readonly client: EncryptedFolderClient;
  /** The person's own vault, which can keep a new recovery key. */
  readonly secrets: VaultClient;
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
  name: string;
  remember: boolean;
}

/** What the dialog is about, decided when it opens. */
type Subject =
  /** The pane shows the cleartext of an unlocked vault. */
  | { readonly kind: 'inside'; readonly location: Location }
  | { readonly kind: 'vault'; readonly folder: Location }
  | { readonly kind: 'none'; readonly folder: Location; readonly empty: boolean };

interface Action {
  readonly label: string;
  readonly run: () => void;
}

const emptyFields = (): Fields => ({
  passphrase: '',
  repeat: '',
  current: '',
  recoveryKey: '',
  name: '',
  remember: false,
});

/** A `file://` folder as its path; other locations as their address. */
function shown(location: Location): string {
  return location.uri.startsWith('file://')
    ? decodeURIComponent(location.uri.slice('file://'.length))
    : location.uri;
}

/** Opens, creates and locks Cryptomator vaults around the active pane's folder (task 0535). */
export const EncryptedFolderDialog: FactoryComponent<EncryptedFolderDialogAttrs> = () => {
  let attrs: EncryptedFolderDialogAttrs;
  let wasOpen = false;
  let subject: Subject | undefined;
  let folders: EncryptedFolders | undefined;
  let fields = emptyFields();
  let changing = false;
  let busy = false;
  let error: string | undefined;
  let notice: string | undefined;
  let keeper: RecoveryKeyKeeper | undefined;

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

  async function refresh(): Promise<EncryptedFolders> {
    folders = await attrs.client.getEncryptedFolders();
    setVaultFolders(folders.known);
    setUnlockedVaults(folders.unlocked);
    return folders;
  }

  async function subjectOf(target: EncryptedFolderTarget): Promise<Subject> {
    const { location, cursorFolder } = target;
    if (location.providerId === 'vault') return { kind: 'inside', location };
    // A folder that may not be looked into is simply not the one meant.
    const under =
      cursorFolder === undefined
        ? undefined
        : await attrs.client.inspectEncryptedFolder(cursorFolder).catch(() => undefined);
    if (cursorFolder !== undefined && under?.vaultFolder?.uri === cursorFolder.uri) {
      return { kind: 'vault', folder: cursorFolder };
    }
    const found = await attrs.client.inspectEncryptedFolder(location);
    if (found.vaultFolder) return { kind: 'vault', folder: found.vaultFolder };
    // An empty folder under the cursor is where the person means to put a vault.
    return cursorFolder !== undefined && under?.empty === true
      ? { kind: 'none', folder: cursorFolder, empty: true }
      : { kind: 'none', folder: location, empty: found.empty };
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
    keeper = undefined;
    folders = undefined;
    subject = undefined;
    const target = next.open ? next.target() : undefined;
    if (!next.open) return;
    void run(async () => {
      if (target !== undefined) subject = await subjectOf(target);
      const current = await refresh();
      if (subject?.kind === 'vault') {
        // Unlocking without the box ticked forgets the keys, so it starts as things are.
        fields.remember = current.remembered.includes(subject.folder.uri);
      }
      if (subject?.kind === 'none' && !subject.empty) {
        fields.name = t('encryptedFolder', 'defaultName');
      }
    });
  }

  function finish(location: Location): void {
    attrs.navigate(location);
    attrs.onClose();
  }

  function unlockedVault(folder: Location): EncryptedFolder | undefined {
    return folders?.unlocked.find((vault) => vault.folder.uri === folder.uri);
  }

  function remembered(folder: Location): boolean {
    return folders?.remembered.includes(folder.uri) ?? false;
  }

  function lock(location: Location, folder: Location | undefined): void {
    void run(async () => {
      await attrs.client.lockEncryptedFolder(location);
      if (folder !== undefined) finish(parentLocation(folder));
      else attrs.onClose();
    });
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

  function unlock(folder: Location, passphrase: string | undefined): void {
    void run(async () => {
      const opened = await attrs.client.unlockEncryptedFolder(folder, passphrase, fields.remember);
      await refresh();
      finish(opened.location);
    });
  }

  function create(folder: Location, empty: boolean): void {
    const passphrase = chosenPassphrase();
    if (passphrase === undefined) return;
    const name = empty ? undefined : fields.name.trim();
    void run(async () => {
      const created = await attrs.client.createEncryptedFolder(
        folder,
        passphrase,
        fields.remember,
        name,
      );
      fields = emptyFields();
      await refresh();
      // The pane shows the new vault right away, behind the recovery key.
      attrs.navigate(created.location);
      keeper = new RecoveryKeyKeeper(
        attrs.secrets,
        created.recoveryKey,
        name === undefined ? shown(folder) : `${shown(folder)}/${name}`,
      );
      await keeper.start();
    });
  }

  function change(folder: Location): void {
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
  }

  /** Saving the key was the last thing to do here, so the dialog closes when it worked. */
  function saveKey(save: () => Promise<void>): void {
    void run(async () => {
      await save();
      if (keeper?.saved !== true) return;
      toast({ text: t('encryptedFolder', 'keySaved') });
      attrs.onClose();
    });
  }

  /** The dialog's buttons for what it shows; the last one is what Enter does. */
  function actions(): Action[] {
    if (keeper !== undefined) {
      const save = keeper.action();
      return [
        { label: t('encryptedFolder', 'recoverySaved'), run: attrs.onClose },
        ...(save === undefined ? [] : [{ label: save.label, run: () => saveKey(save.run) }]),
      ];
    }
    const close = { label: t('button', 'close'), run: attrs.onClose };
    if (folders === undefined || subject === undefined) return [close];
    if (subject.kind === 'inside') {
      const { location } = subject;
      const open = folders.unlocked.find((vault) => location.uri.startsWith(vault.location.uri));
      return [
        close,
        { label: t('encryptedFolder', 'lock'), run: () => lock(location, open?.folder) },
      ];
    }
    if (subject.kind === 'none') {
      const { folder, empty } = subject;
      return [close, { label: t('encryptedFolder', 'create'), run: () => create(folder, empty) }];
    }
    const { folder } = subject;
    const opened = unlockedVault(folder);
    if (opened !== undefined) {
      return [
        close,
        { label: t('encryptedFolder', 'lock'), run: () => lock(opened.location, undefined) },
        { label: t('encryptedFolder', 'openVault'), run: () => finish(opened.location) },
      ];
    }
    if (changing) {
      return [
        close,
        { label: t('encryptedFolder', 'changePassphrase'), run: () => change(folder) },
      ];
    }
    return [
      close,
      {
        label: t('encryptedFolder', 'changePassphrase'),
        run: () => {
          changing = true;
          fields = emptyFields();
          error = undefined;
        },
      },
      ...(remembered(folder)
        ? [
            {
              label: t('encryptedFolder', 'unlockRemembered'),
              run: () => unlock(folder, undefined),
            },
          ]
        : []),
      {
        label: t('encryptedFolder', 'unlock'),
        // Enter on the empty field takes the remembered keys when there are any.
        run: () =>
          unlock(
            folder,
            fields.passphrase === '' && remembered(folder) ? undefined : fields.passphrase,
          ),
      },
    ];
  }

  function field(
    name: 'passphrase' | 'repeat' | 'current' | 'recoveryKey' | 'name',
    label: string,
    focused = false,
  ): m.Children {
    return m('label.fm-vault-field', [
      m('span', label),
      m('input', {
        type: name === 'recoveryKey' || name === 'name' ? 'text' : 'password',
        name,
        autocomplete: 'off',
        spellcheck: false,
        value: fields[name],
        // After the dialog has opened, which takes the focus itself.
        ...(focused
          ? {
              oncreate: ({ dom }: m.VnodeDOM) => {
                requestAnimationFrame(() => (dom as HTMLInputElement).focus());
              },
            }
          : {}),
        oninput: (event: Event) => {
          fields[name] = (event.target as HTMLInputElement).value;
        },
      }),
    ]);
  }

  function idle(current: EncryptedFolders): m.Children {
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

  /** Remembering and the idle time share a line. */
  function options(current: EncryptedFolders): m.Children {
    return m('.fm-encrypted-options', [
      m('label.fm-vault-check', [
        m('input[type=checkbox]', {
          checked: fields.remember,
          onchange: (event: Event) => {
            fields.remember = (event.target as HTMLInputElement).checked;
          },
        }),
        m('span', t('encryptedFolder', 'remember')),
      ]),
      idle(current),
    ]);
  }

  function form(children: m.Children): m.Children {
    return m(
      'form.fm-vault-form',
      {
        onsubmit: (event: Event) => {
          event.preventDefault();
          actions().at(-1)?.run();
        },
      },
      // Lets Enter submit; the visible buttons are the dialog's own.
      [children, m('button', { type: 'submit', hidden: true })],
    );
  }

  function content(current: EncryptedFolders): m.Children {
    if (keeper !== undefined) return form(keeper.render());
    if (subject === undefined) return m('p', t('encryptedFolder', 'noFolder'));
    if (subject.kind === 'inside') {
      const { location } = subject;
      const open = current.unlocked.find((vault) => location.uri.startsWith(vault.location.uri));
      return [
        m('p', t('encryptedFolder', 'open')),
        open === undefined ? undefined : m('p.fm-vault-muted', shown(open.folder)),
        idle(current),
      ];
    }
    const { folder } = subject;
    if (subject.kind === 'none') {
      return form([
        m('p', t('encryptedFolder', 'createHint')),
        m('p.fm-vault-muted', shown(folder)),
        subject.empty
          ? undefined
          : [
              m('p', t('encryptedFolder', 'notEmpty')),
              field('name', t('encryptedFolder', 'folderName'), true),
            ],
        field('passphrase', t('encryptedFolder', 'newPassphrase'), subject.empty),
        field('repeat', t('encryptedFolder', 'repeatPassphrase')),
        options(current),
      ]);
    }
    if (unlockedVault(folder) !== undefined) {
      return [
        m('p', t('encryptedFolder', 'open')),
        m('p.fm-vault-muted', shown(folder)),
        idle(current),
      ];
    }
    return form([
      m('p.fm-vault-muted', shown(folder)),
      changing
        ? [
            field('current', t('encryptedFolder', 'currentPassphrase')),
            field('recoveryKey', t('encryptedFolder', 'orRecoveryKey')),
            field('passphrase', t('encryptedFolder', 'newPassphrase')),
            field('repeat', t('encryptedFolder', 'repeatPassphrase')),
          ]
        : [field('passphrase', t('encryptedFolder', 'passphrase'), true), options(current)],
    ]);
  }

  return {
    oninit: ({ attrs: next }) => sync(next),
    onbeforeupdate: ({ attrs: next }) => {
      sync(next);
    },
    view: () => {
      // A recovery key is shown once: a stray click or Escape must not discard it.
      const holding = keeper !== undefined;
      return m(LazyModalPanel, {
        id: 'encrypted-folder-dialog',
        isOpen: attrs.open,
        title: t('encryptedFolder', 'title'),
        closeOnEsc: !holding,
        closeOnBackdropClick: !holding,
        showCloseButton: !holding,
        onClose: attrs.onClose,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        description: m('.fm-vault', [
          folders === undefined ? undefined : content(folders),
          notice === undefined ? undefined : m('p', { role: 'status' }, notice),
          error === undefined ? undefined : m('p.fm-vault-error', { role: 'alert' }, error),
        ]),
        buttons: actions().map(({ label, run: press }) => ({
          label,
          disabled: busy,
          onclick: press,
        })),
      });
    },
  };
};
