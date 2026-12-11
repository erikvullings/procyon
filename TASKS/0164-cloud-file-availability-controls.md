# 0164 Cloud file availability controls

Status: done (partial: macOS iCloud and OneDrive free space, Keep Downloaded for OneDrive, iCloud downloading state, Windows detection and OneDrive attrib, progress and cancel; Windows free space for iCloud not applicable; OneDrive live behaviour not yet verified, see Agent Notes)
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
- 2026-12-11 claude: Phase 3, scope option 1. Checked the OS surface first. macOS: `NSFileManager.evictUbiquitousItem`
  is public and frees a local iCloud copy; `brctl` has no evict command and OneDrive's File Provider
  pin/evict is provider-private, so OneDrive keep/free stay out. Windows Cloud Files free space
  (`CfDehydratePlaceholder`) was not built: it cannot be exercised here and dehydrating the wrong file
  loses data.
  - `EntryAvailability` gains `LocalEvictable` (iCloud file, content on device) and `Downloading`
    (dataless iCloud placeholder that iCloud reports as downloading). Classification reads metadata
    only; the iCloud download query runs for dataless iCloud entries alone. One `unsafe` Foundation
    read sits in `fm-vfs-local`, scoped with `#[allow(unsafe_code)]`, because the workspace denies
    unsafe elsewhere. Windows: `OFFLINE` or `RECALL_ON_DATA_ACCESS` marks online-only.
  - `PlatformCapabilities::FREE_LOCAL_SPACE` and `evict_local_copy`, macOS only. The service
    rejects anything but an iCloud file with a local copy before the platform is asked.
  - `POST /api/v1/entries/free-local-space` (`freeLocalSpace`, 204) and the Tauri `free_local_space`
    command. Request DTO renamed `EntryLocationRequestDto` (it was download-specific).
  - `core.freeLocalSpace` ("Free Up Space") is offered only when the selection holds an iCloud file
    with a local copy. Runs one file at a time, then reloads the pane.
  - Large downloads (over 100 MB, after confirmation) show a progress dialog with `n of m` and
    Cancel. Cancel aborts the in-flight request and starts no further file. Server-side cancel is
    not built: the read in flight finishes that one file. The Tauri invoke cannot be aborted, so
    cancel there waits for the current file.
  - Badges: cloud (online-only), download arrow (downloading), check (local copy also in iCloud).
  - Verified: `cargo test` for `fm-domain`, `fm-transport-dto`, `fm-platform`, `fm-platform-macos`,
    `fm-vfs-local`, `fm-application --lib` (only the known `terminal_assist` parallel flakes; serial
    pass), `hydration_routes` 3 passed; `cargo clippy --workspace --all-targets -D warnings` clean;
    `cargo check --target x86_64-pc-windows-msvc -p fm-vfs-local` clean; `vitest` 369 files / 4567
    tests; `tsc` and biome clean; `api:export`/`api:generate` regenerated.
  - Not verified: no real iCloud or OneDrive file was freed or downloaded (the user's data was not
    touched), so the `evictUbiquitousItem` and `downloading` paths run only on the error and
    classification paths in tests. Windows classification is unit-tested by flag value, not on a
    real Cloud Files placeholder.
  - Still open: Windows free space, OneDrive keep/free (no public API), server-side cancel,
    and an iCloud-specific end-to-end check on a real placeholder.
- 2026-12-11 claude: Phase 4, OneDrive. Microsoft's documented Files On-Demand interface: macOS
  `OneDrive /pin|/unpin <path>` (CLI in the app bundle) and Windows `attrib +P -U` / `attrib +U -P`.
  - `CloudProvider` (iCloud, OneDrive) on every entry, from the sync root: macOS `~/Library/CloudStorage/OneDrive-*`
    or iCloud Drive; Windows the `OneDrive*` environment roots. A local file in a cloud root is
    `LocalEvictable`, so Free Up Space now covers OneDrive too.
  - `PlatformCapabilities::ONEDRIVE_FILES_ON_DEMAND`, `set_onedrive_pinned`. The macOS adapter
    runs the CLI with the path as one argument (no shell), fails clearly if the app is missing, and
    reports the CLI's stderr on failure. Windows runs `attrib`.
  - `core.keepDownloaded` (Keep Downloaded): OneDrive files only; other selections get a reason.
    Route `POST /api/v1/entries/keep-downloaded`, Tauri `keep_downloaded`.
  - Free space routes by provider: iCloud evicts, OneDrive unpins. Files only, folders rejected.
  - Badge text changed to "On this device and in the cloud" (covers both services).
  - Not verified live. The Microsoft doc asks for OneDrive to be quit first; untested whether `/unpin`
    works while it runs. No file in the user's OneDrive was changed. Windows commands compile-checked only.
  - Keep Downloaded does not show a pinned state badge; `/getpin` is not called per listing entry.
  - Verified: `cargo test` for domain, transport DTO, platform, platform-macos (fake CLI test checks
    argv and failure), platform-windows, vfs-local, application `--lib` (serial all pass; parallel
    `terminal_assist` flakes pre-existing), `hydration_routes` 4; clippy `-D warnings` clean; Windows
    `cargo check` clean; vitest 369 files / 4567 tests; tsc and biome clean.
- 2026-12-11 claude: OneDrive live test (disposable file created by me in OneDrive, deleted afterwards).
  Findings with the app running: `OneDrive /unpin` made the file dataless and `/getpin` reported
  `Unpinned`; `/pin` made it local in about 5 s and reported `Pinned`. The CLI exits 1 after both
  successful commands, and exits 0 for a missing path, so the exit status is not trusted. The adapter
  now verifies the file's `SF_DATALESS` state (unpin: online-only within 120 s, pin: local within 120 s).
  Live check: `cargo test -p fm-platform-macos onedrive_live -- --ignored` with
  `PROCYON_ONEDRIVE_TEST_FILE` set, passed in about 10 s.
  Still untested: Windows `attrib` on a real OneDrive file; behaviour under sync conflicts.

