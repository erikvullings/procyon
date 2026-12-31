# 0531 Notes: backlinks, daily note, quick capture, pasted images

Status: in progress (implemented; desktop image drop and real-desktop checks open)
Priority: low
Subsystem: frontend, backend, notes
Depends on: 0512

## Context
Notes (0337, 0358) are Markdown files in a chosen folder, with tags, search (semantic or text),
wiki links in the editor and terminal-session runbooks. Things people use daily in note tools that
are missing:
- **Backlinks**: which notes link to this one.
- **Renaming** a note does not update `[[links]]` to it.
- **Daily note**: one shortcut to open or create today's note from a template.
- **Quick capture**: a global shortcut (desktop) that appends a line to the inbox or daily note
  without switching windows.
- **Pasting an image** into a note does not save it as an attachment and insert the link.

## Acceptance Criteria
- A backlinks panel under the note (and in the viewer for notes), from a link index kept up to date
  by the notes folder watcher.
- Renaming or moving a note through Procyon offers to update links to it (preview of changed notes,
  one undoable operation).
- "Today's note" action with a template and date format setting.
- Desktop: a global shortcut opens a small capture window; Enter appends to the target note.
- Pasting or dropping an image saves it to an `attachments/` folder next to the note (setting) and
  inserts a Markdown image link.
- Tests: backlink index update on save; link rewrite on rename; pasted image saved and linked.

## Start here
- `frontend/src/features/notes/notes-controller.ts`, `notes-state.ts`, `notes-actions.ts`.
- Wiki links in the editor: search `wikilink` in `frontend/src/features/editor/`.
- Notes backend: `crates/fm-application/src/agent/notes/` and the `NotesService`.

## Steps
1. Backend link index: parse `[[Target]]` and `[text](relative.md)` links of every note in the notes
   folder; keep a map target → sources; update on the notes-folder watcher events.
2. Backlinks panel under the note in the editor and viewer.
3. Rename/move a note through Procyon: compute affected notes, show a preview, rewrite links as one
   undoable operation.
4. "Today's note": settings for folder, file-name date format (default `YYYY-MM-DD`) and template file.
5. Desktop quick capture: global shortcut (Tauri global-shortcut plugin) opens a small window; Enter
   appends `- <text>` to the target note (inbox or today's note).
6. Paste/drop image into a note: save to `attachments/` next to the note (setting) as
   `<note>-<timestamp>.png` and insert `![](attachments/…)`.

## Verify
- Tests: backlink index updates on save; rename rewrites links; pasted image saved and linked.
- `pnpm --dir frontend exec vitest run src/features/notes src/features/editor`;
  `cargo nextest run -p fm-application notes`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the notes review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: implemented. Backend in `agent/notes/` (`links`, `index`, `rename`,
  `rename_executor`, `write`), `UndoAction::RestoreNoteRename`, routes and commands, `notesPreferences`
  settings; frontend backlinks panel, rename dialog with preview, today's note, quick capture,
  pasted images. Differences from the criteria:
  - The link index is refreshed when asked (stamp-checked walk), not by a folder watcher.
  - The capture shortcut is off until set in Settings → Notes.
  - Rename backups stay in `<notes>/.procyon-backups/` when a rename is never undone.
  - Open: desktop drop of an image file from the OS (Tauri delivers it as a native drop, not a DOM
    event; paste works, and drop works in the browser).
  - Not verified on a real desktop: global shortcut, capture window, image paste in the webview.
  - The mock host has no note files in its file tree, so backlinks and today's note were covered by
    tests only; setup, quick capture and settings were checked in the mock UI.
- 2026-12-31 claude: status kept. Implemented in `74ae1574`. Open: desktop image drop from the OS, global shortcut, capture window, image paste in the webview.
