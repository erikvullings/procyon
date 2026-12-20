# 0531 Notes: backlinks, daily note, quick capture, pasted images

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the notes review.
