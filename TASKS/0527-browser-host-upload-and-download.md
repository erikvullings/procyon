# 0527 Browser host: upload from and download to the person's computer

Status: open
Priority: high
Subsystem: frontend, server, transport
Depends on: none

## Context
In the HTTP host the browser shows the *server's* filesystem. That is the point of server mode (a
NAS, a lab machine, a VPS behind the documented reverse proxy). Yet there is no way to move a file
between the computer the browser runs on and the server:
- Dropping files from the desktop onto a pane does nothing in the browser host (drag-in is
  Tauri-only, `nativeDragOut`/drag-in capability).
- There is no "Download" to the browser's computer. `downloadEntry` downloads cloud placeholders on
  the server, and `fm-server` has no route serving a file as an attachment.
- There is no "Upload…" action with a file picker.

## Acceptance Criteria
- Upload: dropping files or folders from the OS onto a pane, folder row, tab or the tree
  (`DataTransferItem.webkitGetAsEntry` for folders), and an "Upload…" action with a file/folder
  picker. Uploads stream in chunks to a new resumable upload endpoint and are published through the
  operation engine, with the same conflict rules, progress, pause/cancel and journal as any copy
  (spec §35: no silent overwrite).
- Download: "Download" for a file (with `Content-Disposition`, range support) and for folders or
  multi-selections (a ZIP streamed on the fly, no temporary archive on the server), with a size
  confirmation above a threshold.
- Both go through session auth (0521), respect accessible roots and the request size limits, and
  are recorded in the audit log.
- Tauri keeps native drag in/out; the action names are the same in both hosts.
- Tests: chunked upload resumes after an interrupted chunk; a conflict asks; folder download is a
  valid ZIP; a path outside the accessible roots is refused.

## Agent Notes
- 2026-12-20 claude: drafted from the drag-and-drop review.
