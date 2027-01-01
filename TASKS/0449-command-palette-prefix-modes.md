# 0449 Command-palette prefix modes

Status: open
Priority: low
Subsystem: frontend
Depends on: 0051

## Context
Sumatra File Manager's palette switches mode by the first character: `>` commands, `@` open
tabs, `#` history, `$` favourites and locations, `!` run a program, `=` settings, `:` ask AI;
typing one of these in the file list opens the palette in that mode. Procyon's palette
(`frontend/src/features/command-palette/`) searches commands only.

## Acceptance Criteria
- Prefixes: `>` commands (default), `@` tabs across workspaces, `#` recent locations, `$`
  favourites and saved connections, `,` settings entries (`=` is the calculator, task 0570), `?` help topics, `:` ask the agent
  (opens chat with the text), `!` run in the embedded terminal at the current folder.
- Typing a prefix character in the file list (no modifier) opens the palette in that mode;
  configurable, off for the type-to-select case where it would clash.
- Each mode shows its prefix and a one-line hint; Backspace on an empty query returns to the
  mode list.
- Same behaviour in desktop and browser hosts; i18n for all hints.

## Agent Notes
- 2027-01-01: Settings prefix changed from `=` to `,`: user agreed `=` is the calculator (0570).
