import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { errorText, t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import {
  type Location,
  SETTINGS_SECTIONS,
  type SettingsBackup,
  type SettingsImportChoice,
  type SettingsSection,
  type SettingsSectionPreview,
} from '../../models';
import { importChoices, type SectionDecision } from './transfer-form';

export interface SettingsTransferRequest {
  /** Where an export goes. */
  readonly folder: Location;
  /** A selected bundle, if any. */
  readonly file?: Location;
}

export interface SettingsTransferDialogAttrs {
  readonly request: SettingsTransferRequest | undefined;
  readonly exportSettings: (
    sections: readonly SettingsSection[],
    folder: Location,
  ) => Promise<Location>;
  readonly preview: (file: Location) => Promise<SettingsSectionPreview[]>;
  readonly importSettings: (
    file: Location,
    choices: readonly SettingsImportChoice[],
  ) => Promise<void>;
  readonly listBackups: () => Promise<SettingsBackup[]>;
  readonly restoreBackup: (id: string) => Promise<void>;
  /** Called after an import or restore changed the settings. */
  readonly onApplied: () => void;
  readonly onCancel: () => void;
}

type Mode = 'export' | 'import' | 'restore';

const nameOf = (location: Location): string =>
  decodeURIComponent(location.uri.split('/').pop() ?? '');

export const SettingsTransferDialog: FactoryComponent<SettingsTransferDialogAttrs> = () => {
  let shown: SettingsTransferRequest | undefined;
  let mode: Mode = 'export';
  let chosen = new Set<SettingsSection>(SETTINGS_SECTIONS);
  let previews: SettingsSectionPreview[] | undefined;
  let decisions: Partial<Record<SettingsSection, SectionDecision>> = {};
  let backups: SettingsBackup[] | undefined;
  let message: string | undefined;
  let busy = false;

  /** Runs one request for the dialog that is open now; answers for a closed one are dropped. */
  function run<T>(work: () => Promise<T>, done: (result: T) => void): void {
    const request = shown;
    busy = true;
    message = undefined;
    void work()
      .then((result) => {
        if (shown === request) done(result);
      })
      .catch((error: unknown) => {
        if (shown === request) message = errorText(error);
      })
      .finally(() => {
        if (shown === request) busy = false;
        m.redraw();
      });
  }

  function open(attrs: SettingsTransferDialogAttrs): void {
    shown = attrs.request;
    mode = attrs.request?.file === undefined ? 'export' : 'import';
    chosen = new Set(SETTINGS_SECTIONS);
    previews = undefined;
    decisions = {};
    backups = undefined;
    message = undefined;
    busy = false;
    if (attrs.request !== undefined) select(attrs, mode);
  }

  function select(attrs: SettingsTransferDialogAttrs, next: Mode): void {
    mode = next;
    message = undefined;
    const file = shown?.file;
    if (next === 'import' && file !== undefined && previews === undefined) {
      run(
        () => attrs.preview(file),
        (result) => {
          previews = result;
          decisions = Object.fromEntries(result.map((p) => [p.section, 'merge']));
        },
      );
    }
    if (next === 'restore' && backups === undefined) {
      run(attrs.listBackups, (result) => {
        backups = result;
      });
    }
  }

  function exportBody(): m.Children {
    return [
      m('p.fm-geo-hint', t('settingsTransfer', 'noSecrets')),
      m(
        '.fm-settings-sections',
        SETTINGS_SECTIONS.map((section) =>
          tickBox({
            className: 'fm-image-edit-check',
            checked: chosen.has(section),
            onToggle: (on) => {
              if (on) chosen.add(section);
              else chosen.delete(section);
            },
            label: t('settingsTransfer', `s_${section}`),
          }),
        ),
      ),
    ];
  }

  function importBody(): m.Children {
    if (shown?.file === undefined) return m('p', t('settingsTransfer', 'selectFile'));
    if (previews === undefined) {
      return busy ? m('p', t('settingsTransfer', 'loading')) : undefined;
    }
    return [
      m('p', nameOf(shown.file)),
      previews.map((preview) =>
        m('.fm-settings-preview', { key: preview.section }, [
          m('label.fm-create-directory-field', [
            m('span', t('settingsTransfer', `s_${preview.section}`)),
            m(
              'select.browser-default',
              {
                onchange: (event: Event) => {
                  decisions[preview.section] = (event.currentTarget as HTMLSelectElement)
                    .value as SectionDecision;
                },
              },
              (['merge', 'replace', 'skip'] as const).map((value) =>
                m(
                  'option',
                  { value, selected: decisions[preview.section] === value },
                  t('settingsTransfer', value),
                ),
              ),
            ),
          ]),
          m('details', [
            m(
              'summary',
              t('settingsTransfer', 'summary', {
                added: preview.added.length,
                changed: preview.changed.length,
                removed: preview.removed.length,
              }),
            ),
            m('ul.fm-settings-changes', [
              preview.added.map((entry) => m('li', `+ ${entry}`)),
              preview.changed.map((entry) => m('li', `~ ${entry}`)),
              preview.removed.map((entry) => m('li', `− ${entry}`)),
            ]),
          ]),
        ]),
      ),
      m('p.fm-geo-hint', t('settingsTransfer', 'switchedOff')),
    ];
  }

  function restoreBody(attrs: SettingsTransferDialogAttrs): m.Children {
    if (backups === undefined) {
      return busy ? m('p', t('settingsTransfer', 'loading')) : undefined;
    }
    if (backups.length === 0) return m('p', t('settingsTransfer', 'noBackups'));
    return m(
      'ul.fm-settings-backups',
      backups.map((backup) =>
        m('li.fm-settings-backup-row', { key: backup.id }, [
          m('span', formatDateTime(backup.createdUnix * 1000)),
          m(
            'button.btn-flat',
            {
              type: 'button',
              disabled: busy,
              onclick: () => run(() => attrs.restoreBackup(backup.id), attrs.onApplied),
            },
            t('settingsTransfer', 'restore'),
          ),
        ]),
      ),
    );
  }

  function primary(attrs: SettingsTransferDialogAttrs) {
    const request = attrs.request;
    if (mode === 'export') {
      return [
        {
          label: t('settingsTransfer', 'export'),
          disabled: busy || chosen.size === 0,
          onclick: () => {
            if (request === undefined) return;
            run(
              () =>
                attrs.exportSettings(
                  SETTINGS_SECTIONS.filter((section) => chosen.has(section)),
                  request.folder,
                ),
              (file) => {
                message = t('settingsTransfer', 'exported', { name: nameOf(file) });
              },
            );
          },
        },
      ];
    }
    if (mode === 'restore') return [];
    const choices = importChoices(decisions);
    return [
      {
        label: t('settingsTransfer', 'import'),
        disabled: busy || choices.length === 0,
        onclick: () => {
          const file = request?.file;
          if (file === undefined) return;
          run(() => attrs.importSettings(file, choices), attrs.onApplied);
        },
      },
    ];
  }

  return {
    view: ({ attrs }) => {
      if (attrs.request !== shown) open(attrs);
      return m(LazyModalPanel, {
        title: t('settingsTransfer', 'title'),
        className: 'fm-dense-modal',
        description:
          attrs.request === undefined
            ? undefined
            : m('.fm-settings-transfer', [
                m(
                  '.fm-settings-modes',
                  (['export', 'import', 'restore'] as const).map((value) =>
                    m(
                      'button.btn-flat',
                      {
                        type: 'button',
                        'aria-pressed': String(mode === value),
                        onclick: () => select(attrs, value),
                      },
                      t('settingsTransfer', `tab_${value}`),
                    ),
                  ),
                ),
                mode === 'export'
                  ? exportBody()
                  : mode === 'import'
                    ? importBody()
                    : restoreBody(attrs),
                message === undefined ? undefined : m('p', { role: 'status' }, message),
              ]),
        isOpen: attrs.request !== undefined,
        closeOnEsc: true,
        onToggle: (isOpen: boolean) => {
          if (!isOpen) attrs.onCancel();
        },
        buttons: [{ label: t('button', 'close'), onclick: attrs.onCancel }, ...primary(attrs)],
      });
    },
  };
};
