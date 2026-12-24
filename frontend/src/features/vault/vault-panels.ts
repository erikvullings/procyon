/**
 * The vault's side tasks: a new master password (task 0556) and importing another program's export
 * (task 0558). Typed passwords live in the panel object, which is dropped when the panel closes.
 */
import m from 'mithril';
import type { VaultClient } from '../../api/client/vault-client';
import { t } from '../../i18n';
import type { VaultImportEntry, VaultImportPreview } from '../../models';
import { typeLabel } from './vault-labels';

export type VaultPanel =
  | {
      readonly kind: 'password';
      current: string;
      next: string;
      repeated: string;
      done: boolean;
    }
  | {
      readonly kind: 'import';
      /** The picked file; its text is kept only while this panel is open. */
      file: { readonly name: string; readonly content: string } | undefined;
      preview: VaultImportPreview | undefined;
      added: number | undefined;
    };

export const passwordPanel = (): VaultPanel => ({
  kind: 'password',
  current: '',
  next: '',
  repeated: '',
  done: false,
});

export const importPanel = (): VaultPanel => ({
  kind: 'import',
  file: undefined,
  preview: undefined,
  added: undefined,
});

export interface VaultPanelContext {
  readonly client: VaultClient;
  readonly busy: boolean;
  /** Runs a backend call, showing its failure. */
  readonly run: (work: () => Promise<void>) => Promise<void>;
  readonly fail: (message: string) => void;
  /** Reloads the item list. */
  readonly refresh: () => Promise<void>;
  readonly close: () => void;
}

const REJECTIONS = {
  noSecret: 'rejectedNoSecret',
  badAuthenticator: 'rejectedBadAuthenticator',
  unsupported: 'rejectedUnsupported',
  unreadable: 'rejectedUnreadable',
} as const;

const STATUSES = {
  new: 'importNew',
  differs: 'importDiffers',
  duplicate: 'importDuplicate',
} as const;

function field(
  label: string,
  name: string,
  type: 'text' | 'password',
  value: string,
  oninput: (value: string) => void,
): m.Children {
  return m('label.fm-vault-input', [
    m('span.fm-vault-label', label),
    m('input', {
      type,
      value,
      'data-field': name,
      autocomplete: 'off',
      spellcheck: false,
      oninput: (event: Event) => oninput((event.target as HTMLInputElement).value),
    }),
  ]);
}

function actions(context: VaultPanelContext, primary: m.Children): m.Children {
  return m('.fm-vault-actions', [
    m('button.btn-flat', { type: 'button', onclick: context.close }, t('button', 'cancel')),
    primary,
  ]);
}

function submit(label: string, disabled: boolean, onclick: () => void): m.Children {
  return m('button.btn', { type: 'button', disabled, onclick }, label);
}

function renderPassword(
  panel: Extract<VaultPanel, { kind: 'password' }>,
  context: VaultPanelContext,
): m.Children {
  const change = () => {
    if (panel.next !== panel.repeated) {
      context.fail(t('vault', 'passwordsDiffer'));
      return;
    }
    void context.run(async () => {
      await context.client.changeVaultPassword(panel.current, panel.next);
      panel.current = panel.next = panel.repeated = '';
      panel.done = true;
    });
  };
  return m('.fm-vault-form', { key: 'panel-password' }, [
    m('h5', t('vault', 'changePassword')),
    panel.done
      ? m('p', { role: 'status' }, t('vault', 'passwordChanged'))
      : [
          field(t('vault', 'currentPassword'), 'current', 'password', panel.current, (value) => {
            panel.current = value;
          }),
          field(t('vault', 'newPassword'), 'next', 'password', panel.next, (value) => {
            panel.next = value;
          }),
          field(t('vault', 'repeatPassword'), 'repeated', 'password', panel.repeated, (value) => {
            panel.repeated = value;
          }),
          m('p.fm-vault-warning', t('vault', 'noRecovery')),
        ],
    m('p.fm-vault-muted', t('vault', 'oldCopies')),
    actions(
      context,
      panel.done
        ? undefined
        : submit(
            t('vault', 'change'),
            context.busy || panel.current === '' || panel.next === '',
            change,
          ),
    ),
  ]);
}

function renderEntries(preview: VaultImportPreview): m.Children {
  const line = (entry: VaultImportEntry) =>
    m('li', [
      m('span', entry.title),
      m('span.fm-vault-muted', `${typeLabel(entry.kind)} · ${t('vault', STATUSES[entry.status])}`),
    ]);
  const counts = (['new', 'differs', 'duplicate'] as const)
    .map((status) => ({
      label: t('vault', STATUSES[status]),
      count: preview.entries.filter((entry) => entry.status === status).length,
    }))
    .concat({ label: t('vault', 'importRejected'), count: preview.rejected.length })
    .filter(({ count }) => count > 0);
  return [
    m('p', counts.map(({ label, count }) => `${label}: ${count}`).join(' · ')),
    m('ul.fm-vault-import-list', preview.entries.map(line)),
    preview.rejected.length === 0
      ? undefined
      : [
          m('strong', t('vault', 'importRejected')),
          m(
            'ul.fm-vault-import-list',
            preview.rejected.map((entry) =>
              m('li', [
                m('span', t('vault', 'importRow', entry.row)),
                m('span.fm-vault-muted', t('vault', REJECTIONS[entry.reason])),
              ]),
            ),
          ),
        ],
  ];
}

/** An export is text; anything larger or binary is something else. */
const MAX_IMPORT_BYTES = 8 * 1024 * 1024;

async function readExport(file: File): Promise<string | undefined> {
  if (file.size > MAX_IMPORT_BYTES) return undefined;
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(await file.arrayBuffer());
  } catch {
    return undefined;
  }
}

function renderImport(
  panel: Extract<VaultPanel, { kind: 'import' }>,
  context: VaultPanelContext,
): m.Children {
  const { file, preview } = panel;
  const adding = preview?.entries.filter((entry) => entry.status !== 'duplicate').length ?? 0;
  const pick = (input: HTMLInputElement) => {
    const chosen = input.files?.[0];
    // So that picking the same file again is noticed.
    input.value = '';
    if (chosen === undefined) return;
    panel.file = undefined;
    panel.preview = undefined;
    panel.added = undefined;
    void context.run(async () => {
      const content = await readExport(chosen);
      if (content === undefined) {
        context.fail(t('vault', 'importUnreadable'));
        return;
      }
      const picked = { name: chosen.name, content };
      panel.file = picked;
      const found = await context.client.previewVaultImport(content);
      // Another file was picked meanwhile.
      if (panel.file === picked) panel.preview = found;
    });
  };
  const apply = (content: string) =>
    void context.run(async () => {
      panel.added = await context.client.importIntoVault(content);
      panel.file = undefined;
      panel.preview = undefined;
      await context.refresh();
    });
  return m('.fm-vault-form', { key: 'panel-import' }, [
    m('h5', t('vault', 'import')),
    m('p.fm-vault-muted', t('vault', 'importHint')),
    m('.fm-vault-row', [
      m('label.btn-flat.fm-vault-text.fm-vault-pick', [
        t('vault', 'chooseFile'),
        m('input[type=file]', {
          'data-field': 'source',
          onchange: (event: Event) => pick(event.target as HTMLInputElement),
        }),
      ]),
      file === undefined ? undefined : m('span', file.name),
    ]),
    panel.added === undefined
      ? undefined
      : m('p', { role: 'status' }, t('vault', 'imported', panel.added)),
    preview === undefined ? undefined : renderEntries(preview),
    preview === undefined && panel.added === undefined
      ? undefined
      : m('p.fm-vault-warning', t('vault', 'deleteSource')),
    actions(
      context,
      file === undefined || preview === undefined
        ? undefined
        : submit(t('vault', 'importApply', adding), context.busy || adding === 0, () =>
            apply(file.content),
          ),
    ),
  ]);
}

export function renderPanel(panel: VaultPanel, context: VaultPanelContext): m.Children {
  return panel.kind === 'password' ? renderPassword(panel, context) : renderImport(panel, context);
}
