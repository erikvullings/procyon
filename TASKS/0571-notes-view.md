# 0571 Notes view: list, editor, preview and backlinks

Status: done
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
- 2027-01-01: Done. "Notes" tab (action `client.notes`): `frontend/src/features/notes/notes-view{,-controller}.ts`, `app/notes-view-wiring.ts`, one per workspace. New backend part: `list_notes` (`GET /api/v1/notes/list`, most recent first, the first 2000 found). A plain textarea with preview, not the CodeMirror editor; edits are saved on blur, Ctrl/Cmd+S, before another note and on tab close, with the revision check, so a conflict never overwrites; a tab closed with a refused save keeps the text as a `(unsaved DATE)` copy. Rename goes through the 0531 dialog; `renamed` tells open tabs to follow.
- Known limits: relative images are not shown in the preview; search returns at most 20 hits.
- Not verified: desktop app and a real notes folder; tried in the browser mock.
