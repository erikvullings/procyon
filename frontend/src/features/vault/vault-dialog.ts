/**
 * The vault dialog (task 0555). The open view state, including any revealed secret, lives here and
 * is dropped on locking and closing; it is deliberately never put in the state tree.
 */
import './vault.css';

import m, { type FactoryComponent } from 'mithril';
import type { VaultClient } from '../../api/client/vault-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import {
  appsIcon,
  checkIcon,
  clockIcon,
  copyIcon,
  creditCardIcon,
  externalLinkIcon,
  eyeIcon,
  eyeOffIcon,
  fileImportIcon,
  keyIcon,
  noteIcon,
  passwordIcon,
  pencilIcon,
  plusIcon,
  refreshIcon,
  settingsIcon,
  sparklesIcon,
  terminalIcon,
  trashIcon,
  wifiIcon,
} from '../../components/tabler-icons';
import { tooltip } from '../../components/tooltip';
import { errorText, t } from '../../i18n';
import type {
  VaultItem,
  VaultItemSummary,
  VaultItemType,
  VaultPasswordOptions,
  VaultSecretTarget,
  VaultStatus,
  VaultTotpCode,
} from '../../models';
import { preserveNativeClipboardShortcut } from '../keybindings/native-clipboard';
import { secretClipboard } from './vault-clipboard';
import { fieldLabel, typeLabel } from './vault-labels';
import { draftFromForm, formFromItem, newForm, type VaultForm } from './vault-model';
import { importPanel, passwordPanel, renderPanel, type VaultPanel } from './vault-panels';
import {
  itemsInSection,
  sectionTypes,
  VAULT_SECTIONS,
  type VaultSectionId,
} from './vault-sections';
import { webPageOf } from './web-address';

export interface VaultDialogAttrs {
  readonly open: boolean;
  readonly client: VaultClient;
  /** Opens a web page in the person's default browser. */
  readonly openUrl: (url: string) => Promise<void>;
  readonly onClose: () => void;
}

/** How often the dialog checks whether the backend has locked the vault. */
const SECTIONS = {
  all: { label: 'sectionAll', icon: appsIcon },
  logins: { label: 'sectionLogins', icon: keyIcon },
  codes: { label: 'sectionCodes', icon: clockIcon },
  wifi: { label: 'sectionWifi', icon: wifiIcon },
  keys: { label: 'sectionKeys', icon: terminalIcon },
  cards: { label: 'sectionCards', icon: creditCardIcon },
  notes: { label: 'sectionNotes', icon: noteIcon },
} as const;

const STATUS_POLL_MS = 5_000;
const KEEP_ALIVE_MS = 20_000;
const PROBE_DELAY_MS = 300;

function reasonOf(error: unknown): string | undefined {
  const details = (error as { details?: { reason?: unknown } } | null)?.details;
  return typeof details?.reason === 'string' ? details.reason : undefined;
}

export const VaultDialog: FactoryComponent<VaultDialogAttrs> = () => {
  let client: VaultClient;
  let openUrl: VaultDialogAttrs['openUrl'];
  let wasOpen = false;
  let status: VaultStatus | undefined;
  let path = '';
  let password = '';
  let repeated = '';
  let creating = false;
  let busy = false;
  let error: string | undefined;
  let errorReason: string | undefined;
  let query = '';
  let section: VaultSectionId = 'all';
  let items: VaultItemSummary[] = [];
  let selected: VaultItem | undefined;
  let form: VaultForm | undefined;
  let confirmingDelete = false;
  /** The Settings entry of the sidebar is chosen instead of a section. */
  let settings = false;
  /** A side task of the settings. */
  let panel: VaultPanel | undefined;
  const revealed = new Map<string, string>();
  let code: VaultTotpCode | undefined;
  let statusTimer: ReturnType<typeof setInterval> | undefined;
  let codeTimer: ReturnType<typeof setInterval> | undefined;
  // A reply that arrives after the view moved on is dropped: `view` changes with what is shown in
  // the right-hand side, `searches` with every list request.
  let view = 0;
  let searches = 0;
  let touched = 0;
  /** The path last looked at for a vault, and whether nothing was there. */
  let probedPath: string | undefined;
  let missing = false;
  let probeTimer: ReturnType<typeof setTimeout> | undefined;
  /** The auto-lock minutes while being typed; redraws must not put the old value back. */
  let idleDraft: string | undefined;
  let generator: VaultPasswordOptions = {
    length: 20,
    lowercase: true,
    uppercase: true,
    digits: true,
    symbols: true,
  };

  function stopCode(): void {
    if (codeTimer !== undefined) clearInterval(codeTimer);
    codeTimer = undefined;
    code = undefined;
  }

  /** Drops everything that came out of the vault. */
  function forget(): void {
    view += 1;
    searches += 1;
    stopCode();
    revealed.clear();
    items = [];
    selected = undefined;
    form = undefined;
    panel = undefined;
    settings = false;
    query = '';
    section = 'all';
    password = '';
    repeated = '';
    confirmingDelete = false;
    probedPath = undefined;
    idleDraft = undefined;
    if (probeTimer !== undefined) clearTimeout(probeTimer);
  }

  /** Offers to create a vault when there is none at the path, and to unlock one that is. */
  async function probe(): Promise<void> {
    const asked = path;
    probedPath = asked;
    if (asked === '') return;
    let exists: boolean;
    try {
      exists = await client.probeVaultFile(asked);
    } catch {
      // Not a usable path (yet): unlocking or creating says why.
      return;
    }
    if (asked !== path) return;
    creating = !exists;
    missing = !exists;
    m.redraw();
  }

  function reset(): void {
    forget();
    status = undefined;
    error = undefined;
    errorReason = undefined;
    creating = false;
    busy = false;
    if (statusTimer !== undefined) clearInterval(statusTimer);
    statusTimer = undefined;
  }

  async function run(work: () => Promise<void>): Promise<void> {
    busy = true;
    error = undefined;
    errorReason = undefined;
    try {
      await work();
    } catch (failure) {
      error = errorText(failure);
      errorReason = reasonOf(failure);
      if (errorReason === 'vaultLocked') await refreshStatus();
    } finally {
      busy = false;
      m.redraw();
    }
  }

  async function applyStatus(next: VaultStatus): Promise<void> {
    const wasUnlocked = status?.unlocked === true;
    status = next;
    if (path === '') path = next.path ?? next.suggestedPath ?? '';
    if (wasUnlocked && !next.unlocked) {
      forget();
      await secretClipboard.clearNow();
    }
    if (!wasUnlocked && next.unlocked) await search();
    if (!next.unlocked && probedPath !== path) await probe();
  }

  async function refreshStatus(): Promise<void> {
    const asked = view;
    const next = await client.getVaultStatus();
    // An answer from before a lock or unlock would flip the dialog back.
    if (asked !== view) return;
    await applyStatus(next);
    m.redraw();
  }

  function load(): void {
    void run(refreshStatus);
    statusTimer = setInterval(() => {
      // A failed poll (a server restarting) is retried by the next one.
      void refreshStatus().catch(() => undefined);
    }, STATUS_POLL_MS);
  }

  async function search(): Promise<void> {
    searches += 1;
    const asked = searches;
    const found = await client.searchVaultItems(query);
    if (asked === searches) items = found;
  }

  function show(item: VaultItem): void {
    view += 1;
    stopCode();
    revealed.clear();
    selected = item;
    form = undefined;
    panel = undefined;
    confirmingDelete = false;
    if (item.totp == null) return;
    const tick = async () => {
      if (code !== undefined && code.remainingSeconds > 1) {
        code = { ...code, remainingSeconds: code.remainingSeconds - 1 };
      } else {
        const next = await client.getVaultTotpCode(item.id);
        if (selected?.id !== item.id) return;
        code = next;
      }
      m.redraw();
    };
    // A locked vault is noticed by the status poll, which stops this timer.
    const safeTick = () => void tick().catch(() => undefined);
    codeTimer = setInterval(safeTick, 1_000);
    safeTick();
  }

  /** Typing makes no backend call; this tells the backend the vault is still in use. */
  function keepAlive(): void {
    if (status?.unlocked !== true || Date.now() - touched < KEEP_ALIVE_MS) return;
    touched = Date.now();
    void search().catch(() => undefined);
  }

  function open(): void {
    if (creating && password !== repeated) {
      error = t('vault', 'passwordsDiffer');
      return;
    }
    void run(async () => {
      const next = creating
        ? await client.createVault(path, password)
        : await client.unlockVault(path, password);
      password = '';
      repeated = '';
      await applyStatus(next);
    });
  }

  function save(current: VaultForm): void {
    void run(async () => {
      const asked = view;
      const item = await client.saveVaultItem(draftFromForm(current));
      await search();
      if (asked === view) show(item);
    });
  }

  function typeOf(kind: string): VaultItemType {
    return status?.itemTypes.find((type) => type.kind === kind) ?? { kind, fields: [] };
  }

  /** Runs `use` with a secret, unless the view moved on while it was fetched. */
  async function withSecret(
    id: string,
    target: VaultSecretTarget,
    use: (value: string) => void | Promise<void>,
  ): Promise<void> {
    const asked = view;
    const value = await client.revealVaultSecret(id, target);
    if (asked === view) await use(value);
  }

  function secretButtons(key: string, id: string, target: VaultSecretTarget): m.Children {
    const value = revealed.get(key);
    return [
      m('code.fm-vault-value', value ?? '••••••••'),
      iconButton(
        value === undefined ? t('vault', 'reveal') : t('vault', 'hide'),
        value === undefined ? eyeIcon() : eyeOffIcon(),
        () => {
          if (value !== undefined) revealed.delete(key);
          else
            void run(() =>
              withSecret(id, target, (fetched) => {
                revealed.set(key, fetched);
              }),
            );
        },
      ),
      iconButton(
        t('vault', 'copy'),
        copyIcon(),
        () =>
          void run(() =>
            withSecret(id, target, (fetched) => secretClipboard.copy(client, fetched)),
          ),
      ),
    ];
  }

  /** A button drawn as its icon, named by its tooltip. */
  function iconButton(
    label: string,
    icon: m.Children,
    onclick: () => void,
    attrs: Record<string, unknown> = {},
  ): m.Children {
    return tooltip(
      label,
      m(
        'button.btn-flat.fm-vault-icon',
        { ...attrs, type: 'button', 'aria-label': label, onclick },
        icon,
      ),
    );
  }

  function row(label: string, content: m.Children): m.Children {
    return m('.fm-vault-row', [m('span.fm-vault-label', label), content]);
  }

  /** A login's addresses, one a line, each with its way to the browser. */
  function addressRows(label: string, value: string): m.Children {
    return value
      .split('\n')
      .map((line) => line.trim())
      .filter((line) => line !== '')
      .map((line, index) => {
        const page = webPageOf(line);
        return row(index === 0 ? label : '', [
          m('span.fm-vault-value', line),
          page === undefined
            ? undefined
            : iconButton(
                t('vault', 'openInBrowser'),
                externalLinkIcon(),
                () => void run(() => openUrl(page)),
              ),
          iconButton(
            t('vault', 'copy'),
            copyIcon(),
            () => void run(() => client.copyVaultSecret(line)),
          ),
        ]);
      });
  }

  function renderDetail(item: VaultItem): m.Children {
    const fieldRow = (
      field: VaultItem['fields'][number],
      label: string,
      target: VaultSecretTarget,
    ) => {
      if (!field.isSet) return undefined;
      if (field.name === 'urls' && !field.secret && target.type === 'field') {
        return addressRows(label, field.value ?? '');
      }
      return row(
        label,
        field.secret
          ? secretButtons(`${item.id}:${target.type}:${field.name}`, item.id, target)
          : [
              m('span.fm-vault-value', field.value ?? ''),
              iconButton(
                t('vault', 'copy'),
                copyIcon(),
                () => void run(() => client.copyVaultSecret(field.value ?? '')),
              ),
            ],
      );
    };
    return m('.fm-vault-detail', { key: item.id }, [
      m('h5', item.title),
      m('p.fm-vault-muted', [typeLabel(item.kind), ...item.tags.map((tag) => ` · ${tag}`)]),
      item.fields.map((field) =>
        fieldRow(field, fieldLabel(field.name), { type: 'field', name: field.name }),
      ),
      item.custom.map((field) => fieldRow(field, field.name, { type: 'custom', name: field.name })),
      item.totp == null
        ? undefined
        : [
            row(t('vault', 'code'), [
              m('code.fm-vault-code', code?.code ?? '…'),
              code === undefined
                ? undefined
                : m('span.fm-vault-muted', t('vault', 'secondsLeft', code.remainingSeconds)),
              iconButton(
                t('vault', 'copy'),
                copyIcon(),
                () => void run(() => secretClipboard.copy(client, code?.code ?? '')),
                { disabled: code === undefined },
              ),
            ]),
            row(
              t('vault', 'totpSecret'),
              secretButtons(`${item.id}:totp`, item.id, { type: 'totpSecret' }),
            ),
          ],
      item.recoveryCodesUsed.map((used, index) =>
        row(t('vault', 'recoveryCode', index + 1), [
          secretButtons(`${item.id}:recovery:${index}`, item.id, { type: 'recoveryCode', index }),
          m('label.fm-vault-check', [
            m('input[type=checkbox]', {
              checked: used,
              onchange: (event: Event) => {
                const next = (event.target as HTMLInputElement).checked;
                void run(async () => {
                  const asked = view;
                  const changed = await client.setVaultRecoveryCodeUsed(item.id, index, next);
                  if (asked === view) selected = changed;
                });
              },
            }),
            m('span', t('vault', 'used')),
          ]),
        ]),
      ),
      item.notes === '' ? undefined : m('pre.fm-vault-notes', item.notes),
      m('.fm-vault-actions', [
        iconButton(t('vault', 'edit'), pencilIcon(), () => {
          view += 1;
          form = formFromItem(item, typeOf(item.kind));
        }),
        iconButton(
          confirmingDelete ? t('vault', 'confirmDelete') : t('vault', 'delete'),
          confirmingDelete ? checkIcon() : trashIcon(),
          () => {
            if (!confirmingDelete) {
              confirmingDelete = true;
              return;
            }
            void run(async () => {
              await client.deleteVaultItem(item.id);
              if (selected?.id === item.id) {
                view += 1;
                stopCode();
                selected = undefined;
              }
              await search();
            });
          },
          { className: confirmingDelete ? 'fm-vault-confirm' : '' },
        ),
      ]),
    ]);
  }

  function input(
    label: string,
    value: string,
    oninput: (value: string) => void,
    attrs: Record<string, unknown> = {},
  ): m.Children {
    return m('label.fm-vault-input', [
      m('span.fm-vault-label', label),
      m(attrs.multiline === true ? 'textarea' : 'input', {
        ...(attrs.multiline === true ? { rows: 3 } : { type: attrs.type ?? 'text' }),
        value,
        autocomplete: 'off',
        spellcheck: false,
        placeholder: attrs.placeholder,
        readonly: attrs.readonly,
        oninput: (event: Event) => oninput((event.target as HTMLInputElement).value),
      }),
    ]);
  }

  function checkbox(label: string, checked: boolean, onchange: (checked: boolean) => void) {
    return m('label.fm-vault-check', [
      m('input[type=checkbox]', {
        checked,
        onchange: (event: Event) => onchange((event.target as HTMLInputElement).checked),
      }),
      m('span', label),
    ]);
  }

  function renderGenerator(current: VaultForm, name: string): m.Children {
    const option = (label: string, key: 'lowercase' | 'uppercase' | 'digits' | 'symbols') =>
      checkbox(label, generator[key], (checked) => {
        generator = { ...generator, [key]: checked };
      });
    return m('.fm-vault-generator', [
      iconButton(
        t('vault', 'generate'),
        sparklesIcon(),
        () =>
          void run(async () => {
            current.values[name] = await client.generateVaultPassword(generator);
            revealed.set(`form:${name}`, '');
          }),
      ),
      m('input.fm-vault-length', {
        type: 'number',
        min: 4,
        max: 256,
        value: generator.length,
        'aria-label': t('vault', 'length'),
        oninput: (event: Event) => {
          generator = { ...generator, length: Number((event.target as HTMLInputElement).value) };
        },
      }),
      option('a-z', 'lowercase'),
      option('A-Z', 'uppercase'),
      option('0-9', 'digits'),
      option('#$%', 'symbols'),
    ]);
  }

  function renderForm(current: VaultForm): m.Children {
    const { type } = current;
    return m('.fm-vault-form', { key: `form-${current.id ?? 'new'}` }, [
      m('h5', typeLabel(type.kind)),
      input(t('vault', 'title'), current.title, (value) => {
        current.title = value;
      }),
      type.fields.map((spec) => {
        const stored = current.stored.has(spec.name);
        const visible = revealed.has(`form:${spec.name}`);
        return [
          input(
            fieldLabel(spec.name),
            current.values[spec.name] ?? '',
            (value) => {
              current.values[spec.name] = value;
            },
            {
              multiline: spec.multiline,
              type: spec.secret && !visible ? 'password' : 'text',
              placeholder: stored ? t('vault', 'unchanged') : undefined,
            },
          ),
          stored
            ? checkbox(t('vault', 'clearValue'), current.cleared.has(spec.name), (checked) => {
                if (checked) current.cleared.add(spec.name);
                else current.cleared.delete(spec.name);
              })
            : undefined,
          spec.name === 'password' ? renderGenerator(current, spec.name) : undefined,
        ];
      }),
      current.custom.map((field, index) =>
        m('.fm-vault-custom', [
          input(
            t('vault', 'fieldName'),
            field.name,
            (value) => {
              field.name = value;
            },
            { readonly: field.stored },
          ),
          input(
            t('vault', 'fieldValue'),
            field.value,
            (value) => {
              field.value = value;
            },
            {
              type: field.secret ? 'password' : 'text',
              placeholder: field.stored ? t('vault', 'unchanged') : undefined,
            },
          ),
          field.stored
            ? undefined
            : checkbox(t('vault', 'secret'), field.secret, (checked) => {
                field.secret = checked;
              }),
          iconButton(t('vault', 'remove'), trashIcon(), () => current.custom.splice(index, 1)),
        ]),
      ),
      iconButton(t('vault', 'addField'), plusIcon(), () =>
        current.custom.push({ name: '', value: '', secret: false, stored: false }),
      ),
      input(
        t('vault', 'totpInput'),
        current.totp,
        (value) => {
          current.totp = value;
        },
        { type: 'password', placeholder: current.hasTotp ? t('vault', 'unchanged') : undefined },
      ),
      type.kind === 'website'
        ? m('p.fm-vault-warning', t('vault', 'totpSameVaultWarning'))
        : undefined,
      current.hasTotp
        ? checkbox(t('vault', 'removeTotp'), current.removeTotp, (checked) => {
            current.removeTotp = checked;
          })
        : undefined,
      input(
        t('vault', 'recoveryCodesInput'),
        current.recoveryCodes,
        (value) => {
          current.recoveryCodes = value;
        },
        {
          multiline: true,
          placeholder: current.recoveryCodeCount > 0 ? t('vault', 'replaceCodes') : undefined,
        },
      ),
      current.recoveryCodeCount > 0
        ? checkbox(t('vault', 'removeCodes'), current.removeRecoveryCodes, (checked) => {
            current.removeRecoveryCodes = checked;
          })
        : undefined,
      input(t('vault', 'tags'), current.tags, (value) => {
        current.tags = value;
      }),
      input(
        t('vault', 'notes'),
        current.notes,
        (value) => {
          current.notes = value;
        },
        { multiline: true },
      ),
      m('.fm-vault-actions', [
        m(
          'button.btn-flat',
          {
            type: 'button',
            onclick: () => {
              view += 1;
              form = undefined;
            },
          },
          t('button', 'cancel'),
        ),
        m(
          'button.btn',
          {
            type: 'button',
            disabled: busy || current.title.trim() === '',
            onclick: () => save(current),
          },
          t('button', 'save'),
        ),
      ]),
    ]);
  }

  function renderLocked(current: VaultStatus): m.Children {
    return m(
      'form.fm-vault-unlock',
      {
        onsubmit: (event: Event) => {
          event.preventDefault();
          open();
        },
      },
      [
        m('p.fm-vault-muted', t('vault', 'intro')),
        input(t('vault', 'path'), path, (value) => {
          path = value;
          if (probeTimer !== undefined) clearTimeout(probeTimer);
          probeTimer = setTimeout(() => void probe(), PROBE_DELAY_MS);
        }),
        missing && creating ? m('p', t('vault', 'noVaultYet')) : undefined,
        input(
          t('vault', 'password'),
          password,
          (value) => {
            password = value;
          },
          { type: 'password' },
        ),
        creating
          ? [
              input(
                t('vault', 'repeatPassword'),
                repeated,
                (value) => {
                  repeated = value;
                },
                { type: 'password' },
              ),
              m('p.fm-vault-warning', t('vault', 'noRecovery')),
            ]
          : undefined,
        // Only for the vault it was turned on for.
        !creating && current.keychainEnabled && path === current.path
          ? m(
              'button.btn-flat',
              {
                type: 'button',
                disabled: busy,
                onclick: () =>
                  void run(async () => applyStatus(await client.unlockVaultWithKeychain(path))),
              },
              t('vault', 'unlockWithKeychain'),
            )
          : undefined,
        m('.fm-vault-actions', [
          m(
            'button.btn-flat',
            {
              type: 'button',
              onclick: () => {
                creating = !creating;
                error = undefined;
              },
            },
            creating ? t('vault', 'useExisting') : t('vault', 'createNew'),
          ),
          m(
            'button.btn',
            { type: 'submit', disabled: busy || path === '' || password === '' },
            creating
              ? t('vault', 'create')
              : current.exists
                ? t('vault', 'unlock')
                : t('vault', 'open'),
          ),
        ]),
      ],
    );
  }

  function startNew(kind: string): void {
    view += 1;
    stopCode();
    revealed.clear();
    form = newForm(typeOf(kind));
    selected = undefined;
    panel = undefined;
  }

  function openSettings(): void {
    view += 1;
    stopCode();
    revealed.clear();
    selected = undefined;
    form = undefined;
    panel = undefined;
    error = undefined;
    confirmingDelete = false;
    settings = true;
  }

  /** A plus button: makes the section's one type, or lists the types to choose from. */
  function renderAdd(current: VaultStatus): m.Children {
    const types = sectionTypes(section, current.itemTypes);
    const only = types.length === 1 ? types[0] : undefined;
    if (only !== undefined) {
      return iconButton(`${t('vault', 'add')} ${typeLabel(only.kind)}`, plusIcon(), () =>
        startNew(only.kind),
      );
    }
    return tooltip(
      t('vault', 'add'),
      m('span.btn-flat.fm-vault-icon.fm-vault-add', [
        plusIcon(),
        m(
          'select.browser-default',
          {
            'aria-label': t('vault', 'add'),
            value: '',
            onchange: (event: Event) => {
              const select = event.target as HTMLSelectElement;
              startNew(select.value);
              select.value = '';
            },
          },
          [
            m('option', { value: '', disabled: true }, t('vault', 'add')),
            types.map((type) => m('option', { value: type.kind }, typeLabel(type.kind))),
          ],
        ),
      ]),
    );
  }

  /** Shows a section, closing an item or form that is not part of it. */
  function chooseSection(id: VaultSectionId): void {
    section = id;
    settings = false;
    panel = undefined;
    if (id === 'all') return;
    const belongs =
      form !== undefined
        ? sectionTypes(id, [form.type]).length > 0
        : selected === undefined ||
          itemsInSection(id, [
            {
              ...selected,
              subtitle: '',
              hasCode: selected.totp != null || selected.recoveryCodesUsed.length > 0,
            },
          ]).length > 0;
    if (belongs) return;
    view += 1;
    stopCode();
    revealed.clear();
    selected = undefined;
    form = undefined;
    confirmingDelete = false;
  }

  function renderSections(): m.Children {
    return m('nav.fm-vault-sections', [
      m(
        'ul',
        VAULT_SECTIONS.map(({ id }) => {
          const { label, icon } = SECTIONS[id];
          return m(
            'li',
            m(
              'button',
              {
                type: 'button',
                'data-section': id,
                'aria-current': !settings && section === id ? 'true' : undefined,
                onclick: () => chooseSection(id),
              },
              [
                icon(),
                m('span', t('vault', label)),
                m('span.fm-vault-muted', itemsInSection(id, items).length),
              ],
            ),
          );
        }).concat(
          m(
            'li',
            m(
              'button',
              {
                type: 'button',
                'aria-current': settings ? 'true' : undefined,
                onclick: openSettings,
              },
              [settingsIcon(), m('span', t('vault', 'settings'))],
            ),
          ),
        ),
      ),
    ]);
  }

  /** A button with its icon and name. */
  function textButton(label: string, icon: m.Children, onclick: () => void): m.Children {
    return m('button.btn-flat.fm-vault-text', { type: 'button', onclick }, [
      icon,
      m('span', label),
    ]);
  }

  function renderSettings(current: VaultStatus): m.Children {
    return m('.fm-vault-form', { key: 'settings' }, [
      m('h5', t('vault', 'settings')),
      m('label.fm-vault-idle', [
        m('span', t('vault', 'idleMinutes')),
        m('input', {
          type: 'number',
          min: 5,
          step: 5,
          max: 240,
          value: idleDraft ?? String(current.idleMinutes),
          oninput: (event: Event) => {
            idleDraft = (event.target as HTMLInputElement).value;
          },
          onchange: (event: Event) => {
            const minutes = Math.min(240, Number((event.target as HTMLInputElement).value));
            if (!Number.isInteger(minutes) || minutes < 1) {
              idleDraft = undefined;
              return;
            }
            void run(async () => {
              await applyStatus(await client.setVaultIdleMinutes(minutes));
              idleDraft = undefined;
            });
          },
        }),
      ]),
      current.keychainAvailable
        ? m('.fm-vault-keychain', [
            checkbox(t('vault', 'keychain'), current.keychainEnabled, (enabled) => {
              void run(async () => applyStatus(await client.setVaultKeychain(enabled)));
            }),
            m('p.fm-vault-muted', t('vault', 'keychainHint')),
          ])
        : undefined,
      m('.fm-vault-settings-actions', [
        textButton(t('vault', 'changePassword'), passwordIcon(), () => {
          error = undefined;
          panel = passwordPanel();
        }),
        textButton(t('vault', 'import'), fileImportIcon(), () => {
          error = undefined;
          panel = importPanel();
        }),
      ]),
    ]);
  }

  function renderUnlocked(current: VaultStatus): m.Children {
    const shown = itemsInSection(section, items);
    if (settings) {
      return m('.fm-vault-open', [
        renderSections(),
        m(
          '.fm-vault-settings',
          panel === undefined
            ? renderSettings(current)
            : renderPanel(panel, {
                client,
                busy,
                run,
                fail: (message) => {
                  error = message;
                },
                refresh: search,
                close: () => {
                  panel = undefined;
                  error = undefined;
                },
              }),
        ),
      ]);
    }
    return m('.fm-vault-open', [
      renderSections(),
      m('.fm-vault-side', [
        m('.fm-vault-search', [
          m('input', {
            type: 'search',
            value: query,
            placeholder: t('vault', 'search'),
            'aria-label': t('vault', 'search'),
            oninput: (event: Event) => {
              query = (event.target as HTMLInputElement).value;
              void run(search);
            },
          }),
          renderAdd(current),
        ]),
        shown.length === 0
          ? m('p.fm-vault-muted', t('vault', 'empty'))
          : m(
              'ul.fm-vault-list',
              shown.map((item) =>
                m(
                  'li',
                  { key: item.id },
                  m(
                    'button',
                    {
                      type: 'button',
                      'aria-current': selected?.id === item.id ? 'true' : undefined,
                      onclick: () => {
                        view += 1;
                        const asked = view;
                        void run(async () => {
                          const loaded = await client.getVaultItem(item.id);
                          if (asked === view) show(loaded);
                        });
                      },
                    },
                    [
                      m('strong', item.title),
                      m('span.fm-vault-muted', item.subtitle || typeLabel(item.kind)),
                    ],
                  ),
                ),
              ),
            ),
      ]),
      m(
        '.fm-vault-main',
        form !== undefined
          ? renderForm(form)
          : selected !== undefined
            ? renderDetail(selected)
            : undefined,
      ),
    ]);
  }

  function renderBody(): m.Children {
    return m('.fm-vault', { onkeydown: preserveNativeClipboardShortcut, oninput: keepAlive }, [
      error === undefined
        ? undefined
        : m('.fm-vault-error', { role: 'alert' }, [
            m('span', error),
            errorReason === 'vaultChangedOnDisk'
              ? iconButton(
                  t('vault', 'reload'),
                  refreshIcon(),
                  () =>
                    void run(async () => {
                      await client.reloadVault();
                      await search();
                      view += 1;
                      revealed.clear();
                      // An open form stays: saving it is refused if its item has changed.
                      if (selected !== undefined && form === undefined) {
                        show(await client.getVaultItem(selected.id));
                      }
                    }),
                )
              : undefined,
          ]),
      status === undefined
        ? undefined
        : status.unlocked
          ? renderUnlocked(status)
          : renderLocked(status),
    ]);
  }

  function sync(attrs: VaultDialogAttrs): void {
    client = attrs.client;
    openUrl = attrs.openUrl;
    if (attrs.open === wasOpen) return;
    wasOpen = attrs.open;
    if (attrs.open) load();
    else reset();
  }

  return {
    oninit: ({ attrs }) => sync(attrs),
    onbeforeupdate: ({ attrs }) => sync(attrs),
    onremove: reset,
    view: ({ attrs }) =>
      m(LazyModalPanel, {
        title: t('vault', 'heading'),
        className: 'fm-vault-modal',
        description: attrs.open ? renderBody() : '',
        isOpen: attrs.open,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.onClose();
        },
        buttons: [
          // Locking is wanted often, so it is not behind the settings.
          ...(status?.unlocked === true
            ? [
                {
                  label: t('vault', 'lock'),
                  className: 'fm-vault-lock',
                  onclick: () => void run(async () => applyStatus(await client.lockVault())),
                },
              ]
            : []),
          { label: t('button', 'close'), onclick: attrs.onClose },
        ],
      }),
  };
};
