# 0527 Browser host: upload from and download to the person's computer

Status: in-progress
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
- 2026-12-20 claude: **backend + client done; UI not done.** Done:
  - `fm-server/src/uploads.rs` (staging under `<settings>/uploads`, wiped at startup, 64 open
    uploads max, 1 TiB cap, names validated), `routes/uploads.rs` (`POST /uploads`,
    `GET|PUT|DELETE /uploads/{id}`, `POST /uploads/{id}/finish`). `PUT` is order-checked: a chunk
    that skips ahead gets 409 with the offset to resume from. Finish starts a **Move** from the
    staged file through the engine (conflict policy default Ask, so conflicts ask). Directory must
    be inside accessible roots.
  - `GET /download` (attachment, `application/octet-stream`, range, header-injection-safe
    `Content-Disposition`) and `GET /download/zip?locations=[…]` (streamed, `Stored` entries,
    no temp file; walk in `fm-application::files::download_tree`, symlinks skipped, 100k-file and
    depth-64 caps). `/api/v1/download` is a media-token path, so links work without headers.
  - Audit: `AuditOperation::{Upload, Download}` (first byte of a download only).
  - Frontend client: `api/client/browser-transfer.ts` (`uploadFileInChunks` with retry-from-server
    offset and abort cleanup, `downloadUrl`, `downloadZipUrl`), exposed on `WorkspaceClient`
    (desktop/mock reject).
  - Tests: `apps/fm-server/tests/transfer_routes.rs` (resume, conflict asks, valid ZIP, outside
    roots, name traversal, range) and `browser-transfer.test.ts`.
- **Not done**: pane/folder/tab/tree drop handling (`webkitGetAsEntry`), "Upload…" action with
  pickers, "Download" action with the 1 GB confirmation, progress in the operation centre
  (the delivery is an operation, but byte progress during chunk upload is not surfaced),
  and size-limit configuration beyond the fixed constants. Staged-upload disk quota is not
  enforced; no per-upload expiry sweep beyond startup wipe. A ZIP failing mid-stream aborts the
  connection (browser shows a failed download) rather than producing a short archive.
- **Needs human review before release**: path/roots handling in `routes/uploads.rs` and
  `download_zip.rs`; the staging dir is inside the settings directory.
- 2026-12-20 claude: code-review follow-ups fixed: a failed `finish` (roots re-check or engine
  start) reopens the upload so it can be retried; same-named ZIP selections get ` (2)` suffixes;
  ZIP read errors use Display, not Debug. **Open, for the reviewer:**
  - `validate_location` accepts any non-local provider, so SFTP/FTP/WebDAV locations bypass the
    roots check on upload/download/ZIP (matches existing routes; confirm intended).
  - Roots are checked lexically; a selected root that is a symlink pointing outside is not
    resolved. ZIP children are not re-checked against roots.
  - Abandoned uploads are never expired (only wiped at startup); 64 open uploads can be filled by
    abandoned ones. Uploads are not bound to the creating session (UUIDv4 only).
  - ZIP assembly lives in the route module; should move into an `fm-application` service.
  - Two servers sharing a settings directory wipe each other's staging at startup.
- 2026-12-20 claude: **UI added** (browser-server runtime only; `RuntimeCapabilities.runtime ===
  'browserServer'` → `capabilities.browserTransferSupported`):
  - Core actions `core.uploadFiles`, `core.uploadFolder` (palette / location actions) and
    `core.downloadToComputer` (selection + context menu), hidden on other hosts. Icons and strings
    in all 8 locales (`browserTransfer.*`, `action.*`).
  - `features/transfer/browser-transfer-controller.ts`: drop/picker → chunked uploads with folder
    structure (`webkitGetAsEntry`, folders created first via `createDirectory` with skip policy so
    existing folders merge), stop at first failure; download = one file direct, otherwise ZIP;
    `window.confirm` above 1 GB of known file sizes (folder sizes are not counted).
  - OS-file drags are accepted on pane rows/empty space (folder row = target) and tabs when the
    destination is writable. `onDrop`/`onTabDrop` types widened to `DropEventState`.
  - Tests: controller (upload, failure, progress, download, 1 GB confirm, entry walking),
    availability gating. **Not run in a real browser** (no manual drag/picker test yet).
  - **Still not done:** drop on the directory *tree*; byte progress is a status-bar line, not an
    operation-centre entry (the delivering move does appear there); confirmation uses
    `window.confirm`, not an app dialog; 1 GB check ignores folder contents; no visible "Upload…"
    button (palette only for upload).
- 2026-12-20 claude: closed the UI gaps. Drop on the directory tree (writable folders, browser
  host only); a toolbar Upload button beside the command palette (default layout; custom layouts
  can add `core.uploadFiles`); the 1 GB confirmation is now an app dialog and counts folder
  contents (`calculateFolderSize`; an unreadable folder does not block the download); each upload
  batch is an operation-centre card with live percentage, Cancel (aborts the chunk upload and
  drops the staged bytes) and Dismiss. Tests: controller job/cancel/folder-size cases. Still
  **not exercised in a real browser**; byte progress covers the upload only, the delivering move
  is its own card.
- 2026-12-20 claude: **tested in a real browser** (Vite http runtime + fm-server, test root in
  /tmp): toolbar Upload (20 MB in 3 chunks, byte-identical on disk), conflict dialog on a repeated
  name (Rename kept both), Upload Folder with nested relative paths (structure recreated), OS-style
  drop onto a folder row (synthetic `DragEvent`+`DataTransfer`), single-file and folder download
  (requests 200, ZIP valid, attachment headers). Found and fixed one bug: the pane context read
  `browserTransferSupported` once at start-up, so drops were ignored (now a getter). Not covered:
  real OS drag with `webkitGetAsEntry` directories, tab and tree drops, Safari/Firefox, the save
  dialog itself, a ~1 GB confirmation, cancel mid-upload.
- 2026-12-22 claude: security review (code review agent) findings fixed: an upload that cannot fit
  the free space (counting what is already announced) is refused; idle, skipped and cancelled
  uploads are deleted; staging is 0700/0600. `archive://` paths and per-file download tokens: see
  0521.
- 2026-12-30 claude: **pause and resume** on the upload card (holds before the next chunk and the
  next file; reviewed). A pause longer than the 24 h idle limit loses the staged bytes, and a paused
  upload keeps its slot and reserved space.
  Left: a person's review of the upload/download routes; real OS drag of folders, tab and tree
  drops, Safari/Firefox and the pause button have not been tried in a browser. Open reviewer
  questions above (non-local providers and roots, uploads not tied to a session, two servers on one
  settings folder) are unchanged.
- 2026-12-31 claude: status kept in-progress. Pause and resume in `a075c0ca`. Still open: review of
  the routes and the real-browser checks listed above.
