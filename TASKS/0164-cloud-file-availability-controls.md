# 0164 Cloud file availability controls

Status: open
Priority: medium
Subsystem: backend, frontend, platform
Depends on: 0058, 0101, 0134

## Context

OS-mediated OneDrive and iCloud locations can contain online-only placeholders. Lazy thumbnails now
avoid hydrating an entire folder, but Procyon does not show availability state or let users request
the operating system's download, pin, or local-space reclamation actions.

## Acceptance Criteria

- Directory entries expose a normalized availability state such as local, online-only, downloading,
  pinned, or unknown without forcing file hydration.
- Grid and table views show unobtrusive availability/progress indicators with accessible text.
- Supported platforms expose explicit actions for Download now, Keep downloaded, and Free local
  space; unavailable actions are disabled with a reason.
- Downloading is cancellable where the OS API permits it and progress updates do not block directory
  listing or thumbnail virtualization.
- Thumbnail requests continue to hydrate only visible items and never implicitly pin files.
- Platform adapters isolate OneDrive/iCloud-specific APIs; unsupported providers retain normal local
  behavior.
- Tests cover capability mapping, no-hydration metadata reads, action availability, lazy thumbnail
  interaction, errors, and HTTP/Tauri behavior where applicable.

## Implementation Notes

- Extend platform/provider capabilities rather than detecting cloud roots in frontend components.
- Investigate Windows Cloud Files API and macOS File Provider metadata/actions independently; do not
  claim parity for actions an OS does not expose safely.
- Bulk actions must estimate local-space impact and require confirmation before hydrating a large
  selection.

## Agent Notes

- 2026-08-28: Created as the explicit follow-up to lazy cloud thumbnails. The first phase should be
  read-only availability reporting before adding platform mutation actions.
- 2026-12-11 claude: Phase 1 (read-only availability reporting) only; task stays `open`. Added
  `fm_domain::EntryAvailability { Local, OnlineOnly }` and `EntrySummary.availability:
  Option<_>` (`None` = not reported), mirrored on `EntrySummaryDto` as `availability`
  (`local`/`onlineOnly`, `null` when absent) and in OpenAPI/Orval output. The macOS local provider
  sets it from `st_flags` `SF_DATALESS` on the `lstat` it already performs, so no content is read.
  Other platforms and providers report `None`. Frontend: `EntrySummary.availability` mapping and a
  cloud badge in the name cell with accessible text "Online only" (`table.onlineOnly`, all 8
  locales). Verified: `pnpm api:check`-equivalent regeneration, `cargo clippy --workspace
  --all-targets -D warnings` clean, `cargo test -p fm-vfs-local -p fm-domain -p fm-transport-dto`
  (incl. 4 new `availability` tests) and `-p fm-application -p fm-server` pass (one
  `terminal_assist` test failed once in the full run and passed on re-run, unrelated),
  `vitest run` 367 files / 4548 tests green, `tsc --noEmit` clean, biome clean on touched files.
  Real-data check: `ls -lO ~/Library/CloudStorage/OneDrive-Personal` shows `dataless` on 26
  online-only items; the code path matches that flag, but no automated test can create a dataless
  file, so the listing-level behaviour is verified by the flag-classification unit tests only.
  Not done (remaining acceptance): downloading/pinned states, Download now / Keep downloaded /
  Free local space actions and their capability reporting, bulk-action size estimate and
  confirmation, cancellable download progress, Windows (Cloud Files) and iCloud-specific adapters,
  unsupported-action UI disabling, and HTTP/Tauri tests for actions. Note: the `directory-table`
  test for the badge was written after the mapper test; the Rust flag helper was written together
  with its tests rather than failing first.
- 2026-12-11 claude: Phase 2, "Download Now" only. Checked macOS: `fileproviderctl evaluate` on an
  online-only OneDrive item lists OneDrive's own pin/unpin actions, and no public API lets another
  process evict or pin a File Provider item. So Keep downloaded and Free local space are not
  offered, not disabled, and must not be claimed as parity. Download Now reads the file through
  its provider, which makes macOS materialise it. Server side checks availability before reading
  (local files and folders are never read) and honours the accessible-roots rule. Added
  `POST /api/v1/entries/download` (`downloadEntry`), the Tauri `download_entry` command, a
  `WorkspaceClient.downloadEntry` on all three adapters (mock reports every entry as local), and
  a `core.downloadNow` action: hidden unless the selection reports availability, disabled with a
  reason when nothing in it is online-only or when the placeholders total over 2 GB. Limitations:
  no cancellable progress (the request runs to completion, dropping the HTTP connection stops the
  read), no confirmation dialog, no HTTP route test. Verified: `cargo test` for hydration (4),
  transport DTO (1 new), and action catalog tests; vitest 367 files / 4550 tests green; tsc and
  biome clean; clippy `-D warnings` clean. The `terminal_assist` tests in `fm-application` fail
  intermittently under parallel test threads and pass serially; they are unrelated to this change.
  The real OneDrive file was not hydrated, to avoid changing the user's data without asking.
- 2026-12-11 claude: Phase 2 follow-up. Selections whose placeholders total over 100 MB now open a
  confirmation dialog (`DownloadConfirmDialog`, shell-owned state like the other dialogs) before
  downloading; smaller ones download straight away. Over 2 GB stays refused with a reason. The
  download helper (`download-now.ts`) runs one file at a time, stops at the first failure and
  reloads the pane afterwards. Added `fm-server` integration tests for the route (local file
  reports `alreadyLocal`, folder is 400). Verified: `hydration_routes` 2 passed, `vitest` 368 files /
  4556 tests green, `tsc` and biome clean. Still open: cancellable progress, Windows Cloud Files and
  iCloud-specific adapters (iCloud placeholders also carry `SF_DATALESS`, not separately tested),
  and the pinned/downloading states.
