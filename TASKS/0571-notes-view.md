# 0571 Notes view: list, editor, preview and backlinks

Status: open
Priority: low
Subsystem: frontend
Depends on: none

## Context
A small personal knowledge view over the existing notes, like a simple Obsidian.

## Acceptance Criteria
- A tab with note list and search on the left; editor with preview and backlinks on the right.
- Daily note, new note and rename (with link updates) reachable from it.
- No graph view, plugins or canvas. Notes stay plain Markdown, so Obsidian can open the same folder.
- Desktop and browser; large folders virtualized; i18n.

## Implementation Notes
- Assemble what exists: `NotesService`, `frontend/src/features/notes/` (backlinks panel, controller, link updates), tasks 0337, 0512, 0531.
- 0531 still has open real-desktop checks.

## Agent Notes
- 2027-01-01: Written from a design interview with the user; decisions above are agreed. Not started.
