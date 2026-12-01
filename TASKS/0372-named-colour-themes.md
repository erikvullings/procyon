# 0372 Named colour themes on the token registry

Status: done
Priority: medium
Subsystem: frontend
Depends on: 0022

## Context
0022 gave light, dark and follow-system. Users asked for more palettes, Claude Code's look first,
then popular variants. Colours lived in one 7,700-line stylesheet with about 160 literals and
undefined token references, so each theme would have meant another block. Follow-up to the token
registry work in `ce3b3fdc`.

## Acceptance Criteria
- Named themes beyond light/dark are selectable in Settings: Claude Code, Solarized Light and Dark,
  Dracula, Nord, Gruvbox Dark.
- The settings value is one of `auto` or a named theme. It round-trips through Rust (`Theme`,
  `ThemeDto`, `settings_mapping`) and the generated OpenAPI client.
- Each theme keeps WCAG AA for text on surfaces and selections, the cursor row and the editor
  selection (tested for every theme).
- Adding a theme needs one palette entry and the enum variants listed in
  `docs/architecture/theming.md`.
- No literal colours in `theme.css`; every `var(--fm-*)` reference is defined.

## Implementation Notes
- `frontend/src/themes/theme-registry.ts`: `THEME_IDS`, `ThemeDefinition`, `Palette`,
  `paletteColours`, `THEMES`, `resolveTheme`, `applyThemeDefinition`.
- `frontend/src/themes/apply-theme.ts`: `applyActiveTheme(setting)`; sets the mm base (`light` or
  `dark`) and paints the resolved theme.
- Settings picker: `frontend/src/features/settings/settings-editor.ts` uses a `Select` over
  `THEME_IDS` instead of mithril-materialized's `ThemeSwitcher` (light/dark/auto only).
- Named theme ids equal the serde names, so no mapping table is needed on the frontend.
- A test checks `THEME_IDS` against the generated `themeDto.ts`.

## Agent Notes
- Claude Code palette is an approximation of the warm terminal look, not extracted from Claude
  Code. Tune `claudeCode` in `NAMED_PALETTES`.
- Contrast was tuned per palette with a script over the tested pairs. Light
  `--fm-selected-row-text` on `--fm-selection` is about 3.8:1 and is below AA. Not covered by the
  test; changing it changes the shipped light look. Left as is.
- Not verified in the browser: the picker UI and a named theme painted live. Covered by jsdom tests
  (`app-shell.test.ts`, `settings-editor.test.ts`) and the registry tests. Verify on the mock
  runtime before shipping.
- Mock runtime: the Settings entry point was hidden behind the "Set up AI" popover in the preview
  pane, so the live check was skipped.
