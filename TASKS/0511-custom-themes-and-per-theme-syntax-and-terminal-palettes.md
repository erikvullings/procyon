# 0511 Custom themes, per-theme syntax and terminal colours, live updates

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the theme/editor/terminal review.
