/**
 * The theme picker and the editor for the person's own themes (task 0511). Every change goes to
 * the settings draft, so the whole app previews it live and Cancel undoes it.
 */
import m, { type FactoryComponent } from 'mithril';
import { Select, TextInput } from 'mithril-materialized';
import { t } from '../../i18n';
import {
  activeCustomTheme,
  type CustomTheme,
  copyTheme,
  definitionFromCustom,
  EDITABLE_COLOUR_TOKENS,
  MAX_CUSTOM_THEMES,
  NO_CUSTOM_THEMES,
  type ThemeSettings as StoredThemes,
} from '../../themes/custom-theme';
import { exportTheme, importTheme } from '../../themes/importers';
import { ANSI_NAMES, SYNTAX_TOKENS } from '../../themes/syntax-tokens';
import { THEME_IDS, THEMES, type ThemeId, type ThemeSetting } from '../../themes/theme-registry';
import './theme-settings.css';

export interface ThemeSettingsAttrs {
  readonly theme: ThemeSetting;
  readonly themes: StoredThemes | undefined;
  readonly onChange: (patch: {
    readonly theme?: ThemeSetting;
    readonly themes?: StoredThemes;
  }) => void;
}

const CUSTOM_PREFIX = 'custom:';

function download(name: string, contents: string): void {
  const url = URL.createObjectURL(new Blob([contents], { type: 'application/json' }));
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = `${name.replaceAll(/[^a-z0-9]+/gi, '-').toLowerCase() || 'theme'}.json`;
  anchor.click();
  URL.revokeObjectURL(url);
}

function colourField(label: string, value: string, onInput: (value: string) => void): m.Vnode {
  return m('label.fm-theme-token', [
    m('input[type=color]', {
      value,
      oninput: (event: Event) => onInput((event.target as HTMLInputElement).value),
    }),
    m('span', label),
  ]);
}

export const ThemeSettings: FactoryComponent<ThemeSettingsAttrs> = () => {
  let source: ThemeId = 'dark';
  let guessed: readonly string[] = [];
  let failed = false;
  let full = false;

  /** Stores `custom` and makes it the theme shown. */
  function show(attrs: ThemeSettingsAttrs, custom: CustomTheme): void {
    const themes = attrs.themes ?? NO_CUSTOM_THEMES;
    const exists = themes.custom.some((theme) => theme.id === custom.id);
    full = !exists && themes.custom.length >= MAX_CUSTOM_THEMES;
    if (full) return;
    attrs.onChange({
      theme: custom.basedOn,
      themes: {
        custom: exists
          ? themes.custom.map((theme) => (theme.id === custom.id ? custom : theme))
          : [...themes.custom, custom],
        activeCustomId: custom.id,
      },
    });
  }

  function choose(attrs: ThemeSettingsAttrs, id: string): void {
    const themes = attrs.themes ?? NO_CUSTOM_THEMES;
    const custom = themes.custom.find((theme) => `${CUSTOM_PREFIX}${theme.id}` === id);
    guessed = [];
    if (custom !== undefined) {
      show(attrs, custom);
      return;
    }
    attrs.onChange({
      theme: id as ThemeSetting,
      themes: { ...themes, activeCustomId: null },
    });
  }

  async function readFile(attrs: ThemeSettingsAttrs, input: HTMLInputElement): Promise<void> {
    const file = input.files?.[0];
    input.value = '';
    if (file === undefined) return;
    failed = false;
    guessed = [];
    try {
      const result = importTheme(file.name, await file.text(), crypto.randomUUID());
      show(attrs, result.theme);
      if (!full) guessed = result.guessed;
    } catch {
      failed = true;
    }
    m.redraw();
  }

  function editor(attrs: ThemeSettingsAttrs, custom: CustomTheme): m.Children {
    const set = (patch: Partial<CustomTheme>) => show(attrs, { ...custom, ...patch });
    // Complete and normalised, whatever the stored theme left out.
    const shown = copyTheme(definitionFromCustom(custom), custom.id, custom.name);
    const terminal = shown.terminal;
    const group = (title: string, fields: m.Children) =>
      m('fieldset.fm-theme-group.col.s12', [m('legend', title), m('.fm-theme-tokens', fields)]);
    return [
      m('.row', [
        m(TextInput, {
          className: 'col s12 m6',
          label: t('themeEditor', 'name'),
          value: custom.name,
          oninput: (name: string) => set({ name }),
        }),
        m('.col.s12.m6.fm-theme-actions', [
          m(
            'button.btn-flat.fm-theme-export',
            { type: 'button', onclick: () => download(custom.name, exportTheme(custom)) },
            t('themeEditor', 'export'),
          ),
          m(
            'button.btn-flat.fm-theme-delete',
            {
              type: 'button',
              onclick: () => {
                const themes = attrs.themes ?? NO_CUSTOM_THEMES;
                guessed = [];
                full = false;
                attrs.onChange({
                  themes: {
                    custom: themes.custom.filter((theme) => theme.id !== custom.id),
                    activeCustomId: null,
                  },
                });
              },
            },
            t('themeEditor', 'delete'),
          ),
        ]),
      ]),
      m('.row', [
        group(
          t('themeEditor', 'interfaceColours'),
          EDITABLE_COLOUR_TOKENS.map((token) =>
            colourField(token.replace('--fm-', ''), shown.colours[token] ?? '', (value) =>
              set({ colours: { ...shown.colours, [token]: value } }),
            ),
          ),
        ),
        group(
          t('themeEditor', 'syntaxColours'),
          SYNTAX_TOKENS.map((token) =>
            colourField(token, shown.syntax[token] ?? '', (value) =>
              set({ syntax: { ...shown.syntax, [token]: value } }),
            ),
          ),
        ),
        group(t('themeEditor', 'terminalColours'), [
          ...(['foreground', 'background', 'cursor', 'selection'] as const).map((key) =>
            colourField(key, terminal[key], (value) =>
              set({ terminal: { ...terminal, [key]: value } }),
            ),
          ),
          ...ANSI_NAMES.map((name, index) =>
            colourField(name, terminal.ansi[index] ?? '', (value) =>
              set({
                terminal: {
                  ...terminal,
                  ansi: ANSI_NAMES.map((_, i) => (i === index ? value : (terminal.ansi[i] ?? ''))),
                },
              }),
            ),
          ),
        ]),
      ]),
    ];
  }

  return {
    view: ({ attrs }) => {
      const custom = activeCustomTheme(attrs.themes);
      return [
        m('.row', [
          m(Select<string>, {
            className: 'col s12 fm-theme-picker',
            label: t('settings', 'theme'),
            options: [
              { id: 'auto', label: t('settings', 'systemDefault') },
              ...THEME_IDS.map((id) => ({ id: id as string, label: THEMES[id].name })),
              ...(attrs.themes?.custom ?? []).map((theme) => ({
                id: `${CUSTOM_PREFIX}${theme.id}`,
                label: theme.name,
              })),
            ],
            checkedId: custom === undefined ? attrs.theme : `${CUSTOM_PREFIX}${custom.id}`,
            onchange: ([value]) => value !== undefined && choose(attrs, value),
          }),
        ]),
        m('.row', [
          m(Select<ThemeId>, {
            className: 'col s8 m6',
            label: t('themeEditor', 'newFrom'),
            options: THEME_IDS.map((id) => ({ id, label: THEMES[id].name })),
            checkedId: source,
            onchange: ([value]) => {
              if (value !== undefined) source = value;
            },
          }),
          m('.col.s4.m6.fm-theme-actions', [
            m(
              'button.btn-flat.fm-theme-create',
              {
                type: 'button',
                onclick: () => {
                  guessed = [];
                  failed = false;
                  const name = t('themeEditor', 'copyName', { name: THEMES[source].name });
                  show(attrs, copyTheme(THEMES[source], crypto.randomUUID(), name));
                },
              },
              t('themeEditor', 'create'),
            ),
            m('label.btn-flat.fm-theme-import', { title: t('themeEditor', 'importHint') }, [
              t('themeEditor', 'import'),
              m('input[type=file]', {
                accept: '.json,.jsonc,.itermcolors,.yaml,.yml',
                onchange: (event: Event) => void readFile(attrs, event.target as HTMLInputElement),
              }),
            ]),
          ]),
        ]),
        failed
          ? m('p.fm-field-error', { role: 'alert' }, t('themeEditor', 'importFailed'))
          : undefined,
        full
          ? m(
              'p.fm-field-error',
              { role: 'alert' },
              t('themeEditor', 'limitReached', { max: MAX_CUSTOM_THEMES }),
            )
          : undefined,
        guessed.length === 0
          ? undefined
          : m(
              'p.fm-theme-guessed',
              { role: 'status' },
              t('themeEditor', 'guessed', { tokens: guessed.join(', ') }),
            ),
        custom === undefined ? undefined : editor(attrs, custom),
      ];
    },
  };
};
