import { describe, expect, it } from 'vitest';
import { copyTheme, definitionFromCustom } from '../custom-theme';
import { ANSI_NAMES } from '../syntax-tokens';
import { THEMES } from '../theme-registry';
import { exportTheme, importTheme, ThemeImportError } from '.';

const VS_CODE = `{
  // JSONC, as VS Code allows
  "name": "Night // shift",
  "colors": {
    "editor.background": "#101418",
    "editor.foreground": "#d0d8e0",
    "terminal.ansiRed": "#ff5050",
    "editor.selectionBackground": "#ffffff80",
  },
  "tokenColors": [
    { "scope": ["comment", "string.quoted"], "settings": { "foreground": "#607080" } },
    { "scope": "keyword, storage", "settings": { "foreground": "#aa66ff" } },
    { "scope": "keyword.operator", "settings": { "foreground": "#00ffff" } },
  ],
}`;

const component = (name: string, value: number) =>
  `<key>${name} Component</key><real>${value}</real>`;
const itermColour = (key: string, red: number, green: number, blue: number) =>
  `<key>${key}</key><dict>${component('Red', red)}${component('Green', green)}${component('Blue', blue)}</dict>`;
const ITERM = `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
  ${itermColour('Background Color', 0, 0, 0)}
  ${itermColour('Foreground Color', 1, 1, 1)}
  ${itermColour('Ansi 1 Color', 1, 0, 0)}
</dict></plist>`;

const BASE16 = `system: "base16"
name: "Paper"
palette:
  base00: "#ffffff" # background
  base05: '222222'
  base08: "#aa0000"
  base0E: "#6600aa"
`;

const WINDOWS_TERMINAL = JSON.stringify({
  schemes: [{ name: 'Campbell', background: '#0C0C0C', foreground: '#CCCCCC', purple: '#881798' }],
});

describe('theme importers', () => {
  it('reads a VS Code theme, blending alpha and following scope precedence', () => {
    const { theme, guessed } = importTheme('night.json', VS_CODE, 'a');
    expect(theme.name).toBe('Night // shift');
    expect(theme.basedOn).toBe('dark');
    expect(theme.colours['--fm-surface']).toBe('#101418');
    expect(theme.syntax.comment).toBe('#607080');
    expect(theme.syntax.string).toBe('#607080');
    expect(theme.syntax.keyword).toBe('#aa66ff');
    expect(theme.syntax.operator).toBe('#00ffff');
    expect(theme.terminal.ansi[1]).toBe('#ff5050');
    expect(theme.terminal.selection).toBe('#888a8c');
    expect(guessed).toContain('accent');
    expect(guessed).toContain('tag');
    expect(guessed).not.toContain('comment');
    expect(guessed).not.toContain('red');
  });

  it('reads an iTerm2 property list', () => {
    const { theme, guessed } = importTheme('black.itermcolors', ITERM, 'b');
    expect(theme.name).toBe('black');
    expect(theme.terminal.background).toBe('#000000');
    expect(theme.terminal.foreground).toBe('#ffffff');
    expect(theme.terminal.ansi[1]).toBe('#ff0000');
    expect(guessed).toContain('keyword');
  });

  it('reads a base16 scheme', () => {
    const { theme } = importTheme('paper.yaml', BASE16, 'c');
    expect(theme.name).toBe('Paper');
    expect(theme.basedOn).toBe('light');
    expect(theme.colours['--fm-text']).toBe('#222222');
    expect(theme.syntax.keyword).toBe('#6600aa');
    expect(theme.terminal.ansi[1]).toBe('#aa0000');
  });

  it('reads a Windows Terminal scheme, where magenta is purple', () => {
    const { theme } = importTheme('settings.json', WINDOWS_TERMINAL, 'd');
    expect(theme.name).toBe('Campbell');
    expect(theme.terminal.ansi[ANSI_NAMES.indexOf('magenta')]).toBe('#881798');
  });

  it('round-trips its own export', () => {
    const mine = copyTheme(THEMES.nord, 'e', 'Mine');
    const { theme, guessed } = importTheme('mine.json', exportTheme(mine), 'f');
    expect(theme).toEqual({ ...mine, id: 'f' });
    expect(guessed).toEqual([]);
  });

  it('rejects files that are not themes', () => {
    for (const [name, text] of [
      ['a.json', 'nope'],
      ['a.json', '{"hello": 1}'],
      ['a.yaml', 'a: b'],
      ['a.itermcolors', '<?xml version="1.0"?><nothing/>'],
    ] as const) {
      expect(() => importTheme(name, text, 'x'), text).toThrow(ThemeImportError);
    }
  });
});

describe('custom theme definitions', () => {
  it('keeps the built-in colour for values that are not hex colours', () => {
    const mine = copyTheme(THEMES.light, 'g', 'Mine');
    const definition = definitionFromCustom({
      ...mine,
      colours: { ...mine.colours, '--fm-accent': 'url(https://example.org/x)' },
      syntax: { keyword: '#123' },
      terminal: { ...mine.terminal, ansi: [] },
    });
    expect(definition.colours['--fm-accent']).toBe(THEMES.light.colours['--fm-accent']);
    expect(definition.syntax.keyword).toBe('#112233');
    expect(definition.syntax.string).toBe(THEMES.light.syntax.string);
    expect(definition.terminal.ansi).toEqual(THEMES.light.terminal.ansi);
    expect(definition.id).toBe('custom:g');
  });

  it('resolves token references when copying', () => {
    const mine = copyTheme(THEMES.light, 'h', 'Mine');
    expect(mine.colours['--fm-tab-inactive-background']).toBe(
      THEMES.light.colours['--fm-background'],
    );
  });
});
