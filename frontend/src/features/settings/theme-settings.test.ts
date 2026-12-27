import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  copyTheme,
  MAX_CUSTOM_THEMES,
  type ThemeSettings as StoredThemes,
} from '../../themes/custom-theme';
import { THEMES, type ThemeSetting } from '../../themes/theme-registry';
import { ThemeSettings } from './theme-settings';

let root: HTMLElement;
let theme: ThemeSetting;
let themes: StoredThemes;

function mount(): void {
  m.mount(root, {
    view: () =>
      m(ThemeSettings, {
        theme,
        themes,
        onChange: (patch) => {
          theme = patch.theme ?? theme;
          themes = patch.themes ?? themes;
        },
      }),
  });
}

const click = (selector: string) => {
  root.querySelector<HTMLElement>(selector)?.click();
  m.redraw.sync();
};

beforeEach(() => {
  root = document.body.appendChild(document.createElement('div'));
  theme = 'auto';
  themes = { custom: [] };
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('ThemeSettings', () => {
  it('copies a built-in theme, selects it and edits a token', () => {
    mount();
    click('.fm-theme-create');
    const [custom] = themes.custom;
    expect(custom?.basedOn).toBe('dark');
    expect(theme).toBe('dark');
    expect(themes.activeCustomId).toBe(custom?.id);
    const input = root.querySelector<HTMLInputElement>('input[type=color]');
    expect(input?.value).toBe(THEMES.dark.colours['--fm-background']);
    if (input === null) return;
    input.value = '#123456';
    input.dispatchEvent(new Event('input'));
    expect(themes.custom).toHaveLength(1);
    expect(themes.custom[0]?.colours['--fm-background']).toBe('#123456');
  });

  it('deletes the active theme', () => {
    themes = { custom: [copyTheme(THEMES.nord, 'a', 'Mine')], activeCustomId: 'a' };
    mount();
    click('.fm-theme-delete');
    expect(themes).toEqual({ custom: [], activeCustomId: null });
    expect(root.querySelector('input[type=color]')).toBeNull();
  });

  it('imports a theme file and reports what was guessed', async () => {
    mount();
    const input = root.querySelector<HTMLInputElement>('input[type=file]');
    const file = new File(
      ['{"name":"Imp","background":"#000000","foreground":"#ffffff"}'],
      'x.json',
    );
    Object.defineProperty(input, 'files', { value: [file] });
    input?.dispatchEvent(new Event('change'));
    await vi.waitFor(() => expect(themes.custom[0]?.name).toBe('Imp'));
    m.redraw.sync();
    expect(root.querySelector('.fm-theme-guessed')?.textContent).toContain('keyword');
  });

  it('refuses a theme past the limit instead of letting the backend drop it', () => {
    themes = {
      custom: Array.from({ length: MAX_CUSTOM_THEMES }, (_, i) =>
        copyTheme(THEMES.nord, `t${i}`, `T${i}`),
      ),
    };
    mount();
    click('.fm-theme-create');
    expect(themes.custom).toHaveLength(MAX_CUSTOM_THEMES);
    expect(themes.activeCustomId).toBeUndefined();
    expect(root.querySelector('[role=alert]')?.textContent).toContain('64');
  });
});
