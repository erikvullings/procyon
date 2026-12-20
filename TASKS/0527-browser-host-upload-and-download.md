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

## Start here
- Server routes: `apps/fm-server/src/routes/`, auth `apps/fm-server/src/auth.rs`.
- Frontend: `frontend/src/features/drag-drop/drag-drop.ts`, `pointer-file-drag.ts`;
  `frontend/src/api/client/http-file-manager-client.ts`.
- Operation engine entry for copies: `crates/fm-application/src/operations/`.

## Steps
1. Upload API: `POST /uploads` (target dir, file name, size) → upload id; `PUT /uploads/{id}` with
   `Content-Range` chunks of 8 MiB written to a staging file under the app data folder;
   `GET /uploads/{id}` returns the received length (resume); `POST /uploads/{id}/finish` starts a copy
   operation from staging to the target through the engine (conflict rules apply).
2. Frontend: accept OS drops in the HTTP host on panes, folder rows, tabs and tree nodes
   (`dataTransfer.items` → `webkitGetAsEntry()` to walk folders); "Upload…" action with
   `<input type=file multiple>` and a folder variant (`webkitdirectory`). Show progress in the
   operation centre; pause/cancel/resume.
3. Download API: `GET /download?path=` streams a file with `Content-Disposition: attachment` and range
   support; `POST /download/zip { paths }` streams a ZIP built on the fly (`zip` crate in streaming
   mode, no temp file). Use 0521 media tokens for the browser link.
4. Frontend: "Download" action in the HTTP host; confirm above 1 GB.
5. Enforce accessible roots and size limits; log to the audit log.

## Verify
- Tests: interrupted chunk resumes; conflict asks; folder ZIP is valid (`zip` reader); path outside
  roots refused.
- `cargo nextest run -p fm-server`; `pnpm api:export && pnpm api:generate && pnpm api:check`;
  `pnpm --dir frontend exec vitest run src/features/drag-drop src/api`; `pnpm run lint`

## Model guidance
Recommended: **stronger model + human review**. Reason: new upload/download endpoints on a network-facing server; path handling and limits are security-critical.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge, and a person signs off in Agent Notes before release.

## Agent Notes
- 2026-12-20 claude: drafted from the drag-and-drop review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
