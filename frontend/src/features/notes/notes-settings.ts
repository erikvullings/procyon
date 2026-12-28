type TextPreference = Exclude<keyof NotesPreferences, 'captureTarget'>;

/**
 * Settings → Notes (task 0337): where notes live, and buttons to change the folder or to include
 * it in semantic search. Both open the dialogs that ask first; nothing changes from here directly.
 */
import m, { type FactoryComponent } from 'mithril';
import type { NotesClient } from '../../api/client/notes-client';
import { errorText, t } from '../../i18n';
import type { Location, NotesPreferences, NotesSetup } from '../../models';
import { pathInputFromLocation } from '../map/map-settings';

export interface NotesSettingsSectionAttrs {
  readonly client: Pick<
    NotesClient,
    'getNotesSetup' | 'getNotesPreferences' | 'setNotesPreferences'
  >;
  /** Only the desktop app has a global shortcut for quick capture (task 0531). */
  readonly desktop?: boolean;
  /** Opens the notes setup dialog. */
  readonly onChangeFolder: () => void;
  /** Opens the semantic consent for the notes folder; absent when that is not possible. */
  readonly onIndexFolder?: ((root: Location) => void) | undefined;
}

export const NotesSettingsSection: FactoryComponent<NotesSettingsSectionAttrs> = () => {
  let setup: NotesSetup | undefined;
  let error: string | undefined;
  let preferences: NotesPreferences | undefined;
  let saveState: 'idle' | 'saving' | 'saved' = 'idle';
  let saveError: string | undefined;

  function change(patch: Partial<NotesPreferences>): void {
    if (preferences === undefined) return;
    preferences = { ...preferences, ...patch };
    saveState = 'idle';
    saveError = undefined;
  }

  async function save(client: NotesSettingsSectionAttrs['client']): Promise<void> {
    if (preferences === undefined || saveState === 'saving') return;
    saveState = 'saving';
    saveError = undefined;
    try {
      preferences = await client.setNotesPreferences(preferences);
      saveState = 'saved';
    } catch (failure) {
      saveState = 'idle';
      saveError = errorText(failure);
    }
    m.redraw();
  }

  function field(key: TextPreference, label: string, help?: string): m.Children {
    return m('label.col.s12.m6.fm-notes-field', [
      m('span', label),
      m(`input#fm-notes-${key}.browser-default`, {
        type: 'text',
        value: preferences?.[key] ?? '',
        spellcheck: false,
        oninput: (event: Event) => change({ [key]: (event.target as HTMLInputElement).value }),
      }),
      help === undefined ? undefined : m('small.fm-notes-help', help),
    ]);
  }

  function preferencesForm(attrs: NotesSettingsSectionAttrs): m.Children {
    if (preferences === undefined) return undefined;
    return [
      field('dailyFolder', t('notes', 'dailyFolder')),
      field('dailyFormat', t('notes', 'dailyFormat'), t('notes', 'dailyFormatHelp')),
      field('dailyTemplate', t('notes', 'dailyTemplate'), t('notes', 'dailyTemplateHelp')),
      field('attachmentsFolder', t('notes', 'attachmentsFolder')),
      m('label.col.s12.m6.fm-notes-field', [
        m('span', t('notes', 'captureTarget')),
        m(
          'select#fm-notes-captureTarget.browser-default',
          {
            value: preferences.captureTarget,
            onchange: (event: Event) =>
              change({
                captureTarget:
                  (event.target as HTMLSelectElement).value === 'daily' ? 'daily' : 'inbox',
              }),
          },
          [
            m('option', { value: 'inbox' }, t('notes', 'captureInbox')),
            m('option', { value: 'daily' }, t('notes', 'captureDaily')),
          ],
        ),
      ]),
      field('inboxPath', t('notes', 'inboxPath')),
      attrs.desktop === true
        ? field('captureShortcut', t('notes', 'captureShortcut'), t('notes', 'captureShortcutHelp'))
        : undefined,
      m('.col.s12.fm-notes-settings-actions', [
        m(
          'button.btn-flat',
          {
            type: 'button',
            disabled: saveState === 'saving',
            onclick: () => void save(attrs.client),
          },
          t('notes', 'save'),
        ),
        saveState === 'saved'
          ? m('span', { role: 'status' }, t('notes', 'preferencesSaved'))
          : undefined,
        saveError === undefined ? undefined : m('.fm-field-error', { role: 'alert' }, saveError),
      ]),
    ];
  }

  return {
    oninit: ({ attrs }) => {
      attrs.client.getNotesSetup().then(
        (loaded) => {
          setup = loaded;
          m.redraw();
        },
        (failure: unknown) => {
          error = errorText(failure);
          m.redraw();
        },
      );
      attrs.client.getNotesPreferences().then(
        (loaded) => {
          preferences = loaded;
          m.redraw();
        },
        () => {
          // Without them the folder can still be chosen.
          preferences = undefined;
        },
      );
    },
    view: ({ attrs }) => {
      const root = setup?.root ?? undefined;
      const status =
        error ??
        (setup === undefined
          ? ''
          : root === undefined
            ? t('notes', 'settingsNoRoot')
            : setup.rootExists
              ? pathInputFromLocation(root)
              : `${pathInputFromLocation(root)} — ${t('notes', 'settingsMissing')}`);
      return m('.row.fm-notes-settings', [
        m('h4.fm-settings-section-heading.col.s12', t('notes', 'settingsTitle')),
        m('p.col.s12.helper-text', t('notes', 'settingsIntro')),
        m('.col.s12.fm-notes-settings-root', [
          m('span.fm-notes-settings-label', t('notes', 'settingsRoot')),
          m('code.fm-notes-settings-path', { 'data-testid': 'notes-root' }, status),
        ]),
        m('.col.s12.fm-notes-settings-actions', [
          m(
            'button.btn-flat',
            { type: 'button', onclick: () => attrs.onChangeFolder() },
            t('notes', 'settingsChange'),
          ),
          root !== undefined && setup?.rootExists === true && attrs.onIndexFolder !== undefined
            ? m(
                'button.btn-flat',
                {
                  type: 'button',
                  title: t('notes', 'settingsIndexHelp'),
                  onclick: () => attrs.onIndexFolder?.(root),
                },
                t('notes', 'settingsIndex'),
              )
            : undefined,
        ]),
        preferencesForm(attrs),
      ]);
    },
  };
};
