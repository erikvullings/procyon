# 0511 Custom themes, per-theme syntax and terminal colours, live updates

Status: done
Priority: medium
Subsystem: frontend, themes
Depends on: none

## Context
0372 added eight named themes (`light`, `dark`, `claudeCode`, Solarized light/dark, Dracula, Nord,
Gruvbox dark) as fixed token sets in `theme-registry.ts`. Gaps:
- **No custom themes.** People cannot adjust an accent, make their own, or import the palette they
  use in their editor or terminal (VS Code, iTerm2, base16, Windows Terminal).
- **Syntax colours ignore the theme's palette.** `fmHighlightStyle` (`code-mirror-editor.ts`) maps
  every theme to five app tokens: keywords, types and headings share `--fm-accent`. Functions,
  variables, properties, operators, constants, XML tags and attributes have no colour. Dracula in
  Procyon looks nothing like Dracula in an editor.
- **Open terminals keep their old colours.** The xterm theme is read from CSS variables once, when
  the terminal is created (`terminal-drawer.ts`); switching theme or font size later does not
  update running terminals.
- High contrast: only one `forced-colors` rule exists (`workspace-layout.css`); there is no
  high-contrast theme.

## Acceptance Criteria
- A theme definition gains `syntax` (15–20 highlight tags) and `terminal` (16 ANSI colours plus
  cursor and selection) sections; every built-in theme fills them from its upstream palette.
- The highlight style is built from the active theme and used by the editor, the F3 text viewer, the
  diff dialog and terminal markdown.
- Theme or font changes update open terminals (`terminal.options.theme`, `fontSize`) and editors
  without reopening.
- Custom themes: settings → "New theme from …" copies a built-in into an editable token list with
  live preview; import VS Code `*.json` colour themes, iTerm2 `.itermcolors`, base16 YAML and
  Windows Terminal schemes (mapped to tokens, with a report of what was guessed). Stored in settings,
  exportable.
- A high-contrast light and dark theme; `forced-colors: active` handled across panes, dialogs, focus
  rings and selection.
- A test checks text/background contrast (WCAG AA) for every built-in theme's main token pairs,
  using the existing `contrast.ts`.

## Start here
- `frontend/src/themes/theme-registry.ts` (theme definitions), `frontend/src/themes/apply-theme.ts`,
  `frontend/src/themes/contrast.ts`.
- `frontend/src/features/editor/code-mirror-editor.ts` (`fmHighlightStyle`, line 18).
- `frontend/src/features/terminal/terminal-drawer.ts` (xterm theme read once from CSS variables).
- Settings UI: `frontend/src/features/settings/settings-editor.ts`.

## Steps
One PR each: palettes, live updates, custom themes, high contrast.
1. Extend the theme type with `syntax: Record<SyntaxToken, string>` where `SyntaxToken` = keyword,
   type, function, variable, property, string, number, constant, comment, operator, tag, attribute,
   heading, link, regexp, meta, invalid; and `terminal: { foreground, background, cursor, selection,
   ansi: [16 colours] }`. Fill all built-in themes from their upstream palettes (Dracula, Nord, …;
   cite the source URL in a comment).
2. Replace `fmHighlightStyle` with `highlightStyleFor(theme)` mapping Lezer tags to `syntax` tokens;
   use the same function in the viewer and diff dialog.
3. Live updates: subscribe the terminal drawer and editors to the theme/font state stream; on change
   set `terminal.options.theme`, `terminal.options.fontSize`, and reconfigure the editor's highlight
   compartment.
4. Custom themes: settings → "New theme from…" copies a built-in into an editable list with colour
   inputs and live preview; store in settings under `themes.custom`.
5. Importers in `frontend/src/themes/importers/`: VS Code JSON (`colors` + `tokenColors`), iTerm2
   `.itermcolors` (plist XML), base16 YAML, Windows Terminal scheme JSON. Each returns a theme plus a
   list of tokens it had to guess.
6. Add `highContrastLight` and `highContrastDark`; add `@media (forced-colors: active)` rules for
   panes, dialogs, focus rings, selection (use system colours `Highlight`, `CanvasText`, …).
7. Test: every built-in theme passes WCAG AA (4.5:1) for text/background pairs via `contrast.ts`.

## Verify
- `pnpm --dir frontend exec vitest run src/themes`
- `pnpm --dir frontend exec vitest run src/features/editor src/features/terminal`
- `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the theme/editor/terminal review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-26 claude: implemented. Palettes in `themes/builtin-palettes.ts`; `highlightStyleFor` in
  `themes/highlight-style.ts`; live updates via `themes/active-theme.ts`; custom themes in
  `themes/custom-theme.ts`, `themes/importers/`, `features/settings/theme-settings.ts`, stored as
  `themes` in settings; `themes/forced-colors.css`. Built-ins are named `highContrastLight` and
  `highContrastDark`. Diff and terminal code are highlighted line by line. Terminal code blocks use
  the ANSI colour nearest to each syntax colour, so scrollback repaints with the theme. Token names
  in the editor are untranslated identifiers. Named upstream schemes keep their syntax colours, some
  below AA; the AA test covers syntax only for light, dark and high contrast. Not checked: theme
  export/import in the Tauri webview, and forced colours on Windows.
- 2026-12-28 claude (review fixes): a 65th custom theme was selected and then silently dropped by
  the backend's bound; creating or importing past 64 is now refused with a message.
