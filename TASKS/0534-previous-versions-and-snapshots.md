# 0534 Previous versions: Time Machine, shadow copies, ZFS/Btrfs snapshots

Status: needs-info
Priority: medium
Subsystem: backend, frontend, platform
Depends on: none

## Context
Undo (0160) covers Procyon's own operations. When a file was overwritten by another program, or
deleted weeks ago, people need the copies the system already keeps:
- macOS Time Machine backups and local APFS snapshots;
- Windows Volume Shadow Copies ("Previous versions" in Explorer) and File History;
- ZFS (`.zfs/snapshot`), Btrfs and snapper (`.snapshots`) on Linux and NAS shares;
- versions on cloud providers (OneDrive in 0507, S3 object versions).
Explorer and Finder each show only one of these, and none of them on remote providers.

## Acceptance Criteria
- "Previous versions…" on a file or folder lists available versions from every source that applies,
  newest first, with time, size and source.
- Each version can be opened read-only (any viewer), compared with the current file (0513), copied
  out, or restored (through the operation engine, with the usual conflict choice; the current file
  goes to the trash first).
- Sources:
  - macOS: Time Machine via `tmutil listbackups` and the backup volume path mapping; local snapshots
    via `tmutil listlocalsnapshots` (mounting read-only on demand).
  - Windows: shadow copies via the VSS API (`IVssBackupComponents` is admin-only; use the
    `\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopyN` paths exposed through
    `FSCTL_SRV_ENUMERATE_SNAPSHOTS` for shares and `vssadmin list shadows` output where readable)
    and File History folders.
  - Linux/NAS: `.zfs/snapshot/*` and Btrfs/snapper snapshot directories found by walking up from
    the file.
  - Remote: OneDrive versions (0507), S3 `ListObjectVersions` when versioning is on.
- A "browse as of…" mode opens a whole folder as it was in one snapshot, in a pane, read-only.
- Tests with fixture snapshot directories (ZFS/Btrfs layout) and the S3 versioning fixture; manual
  notes for Time Machine and VSS.

## Start here
- Not to be confused with 0268 (Procyon's own folder snapshots); this task reads snapshots the
  operating system or storage keeps.
- Platform adapters: `crates/fm-platform/src/adapter.rs`, `crates/fm-platform-macos/src/lib.rs`,
  `crates/fm-platform-windows/src/lib.rs`, Linux crate from 0496.
- File diff (0513) for "compare with current".

## Steps
One PR per source: ZFS/Btrfs (pure Rust, testable), S3 versions, macOS, Windows.
1. Model: `Version { source: Zfs|Btrfs|Snapper|TimeMachine|LocalSnapshot|ShadowCopy|FileHistory|
   OneDrive|S3, time, size, location: Location /*readable*/ }`; service
   `fn previous_versions(location) -> Vec<Version>` merging all sources, newest first.
2. ZFS: walk up from the file to find `.zfs/snapshot/*/` at a dataset root; candidate =
   `<root>/.zfs/snapshot/<name>/<relative path>` if it exists. Btrfs/snapper: same with
   `.snapshots/<n>/snapshot/`. Tests with fixture directory layouts.
3. S3: `ListObjectVersions` with the key prefix when the bucket has versioning.
4. macOS: `tmutil listbackups` (backup paths) and map the file path into each backup; local snapshots
   via `tmutil listlocalsnapshots /` and mount on demand with `mount_apfs -s <snap> / <tmpdir>`
   (read-only); unmount when the dialog closes.
5. Windows: shadow copies via `vssadmin list shadows` parsing where readable without admin; otherwise
   use `\\localhost\C$\@GMT-YYYY.MM.DD-HH.MM.SS\path` previous-version paths obtained with
   `FSCTL_SRV_ENUMERATE_SNAPSHOTS` on the admin share; record which approach worked. File History:
   look under its configured target folder.
6. Dialog "Previous versions…": list with time, size, source; actions open (read-only), compare,
   copy to…, restore (current file to trash first, then copy back through the engine).
7. "Browse as of…": open the snapshot folder as a read-only location in a pane.

## Verify
- `cargo nextest run -p fm-application versions`; fixture tests for ZFS/Btrfs and S3; manual notes for
  Time Machine and VSS; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **steps 1-2 core (ZFS/snapper/Btrfs discovery) done; everything user-facing open.** Status in-progress.
  - New `fm-vfs-local/src/snapshots.rs` (public `snapshot_versions(path)`): walks up from an
    absolute path, finds `.zfs/snapshot/*` and `.snapshots/*` (snapper `N/snapshot` with
    `info.xml` date, else plain Btrfs), keeps the snapshots that contain the same relative path,
    newest snapshot first; each version has kind, snapshot name and time, the file's mtime, size,
    directory flag and the read-only path. Tests: ZFS with a snapshot that predates the file,
    snapper plus Btrfs layouts with `info.xml` times and ordering, folders, relative path refused.
  - **Not done:** nothing calls it yet (no service method, DTO, endpoint, dialog); the merged
    `Version` model across sources; S3 `ListObjectVersions`; macOS Time Machine and local
    snapshots; Windows shadow copies and File History; open/compare/copy/restore actions;
    "browse as of"; a mounted-ZFS check that the `.zfs` directory belongs to the file's dataset
    (the walk takes the nearest ancestor that has one, which can include a nested mount).
- 2026-12-21 claude: **ZFS/snapper/Btrfs end to end (service, HTTP, Tauri, mock, dialog).**
  - `fm-application/src/files/previous_versions.rs` maps `snapshot_versions` to DTOs
    (`PreviousVersionsRequestDto`/`ResponseDto`, source enum); `FileManagerService::previous_versions`,
    `POST /api/v1/files/previous-versions`, Tauri `previous_versions`, client method in all three
    adapters (mock answers none). Other providers answer an empty list. 2 tests.
  - Frontend: action `client.previousVersions` ("Previous versions..."), dialog with source,
    snapshot, snapshot time, modified, size and a Show button (opens the snapshot folder in the
    active pane, so open/copy out/compare are the normal pane actions). 8 locales.
  - **Still open:** S3 versions, Time Machine, Windows shadow copies/File History, OneDrive
    versions; dedicated compare/copy-out/restore buttons (restore with current file to trash
    first); "browse as of" for a whole folder; a keyboard shortcut and context-menu entry; the
    `.zfs` dataset-boundary check; no frontend test of the dialog itself (only `showLocation`).
- 2026-12-22 claude: **all sources and actions built; what is left needs hardware to verify.**
  - S3: `ListObjectVersions` / `versionId` reads / restore by copy (`fm-vfs-s3/src/versions.rs`),
    fixture with versioning. Restoring an object over 5 GB fails (no multipart copy).
  - macOS (`fm-vfs-local/src/backups.rs`): local snapshots mounted read-only with `mount_apfs`,
    no administrator rights; **checked against a real snapshot**. They stay mounted while Procyon
    runs (a pane may be browsing one) and are unmounted by the next lookup after it exits.
    Time Machine through `tmutil listbackups` (needs Full Disk Access on some systems).
  - Windows: File History from `Config1.xml`; shadow copies through
    `FSCTL_SRV_ENUMERATE_SNAPSHOTS` (`unsafe`, allowed by the owner) and `@GMT-` paths. Works for
    network shares; a local drive goes through `\\localhost\C$`, so only when elevated.
  - ZFS/Btrfs: snapshots of a parent dataset are skipped for a nested one (device check).
  - Actions: restore (the current file or folder goes to the Trash, then the copy runs as an
    operation), save copy, compare, show. Without a selection the action looks up the folder shown
    ("browse as of"). Alt+Shift+V; the context menu lists it.
  - Differences from the steps: snapshot mounts are not released when the dialog closes; cloud
    versions can be restored or saved as a copy but not opened in the viewer directly.
  - **Needs verifying:** Time Machine with a real destination (only the path mapping is tested),
    File History and shadow copies on Windows (parsers are tested; the Windows code is
    cross-compiled, never run).
- 2026-12-22 claude: **the three fixable limits.**
  - S3: objects over 5 GB are copied in parts, keeping content type and modification time. This
    covers restore, rename and same-bucket copy.
  - Service versions (OneDrive, S3) can be opened in the viewer and compared: they are downloaded
    read-only into a per-process temporary folder, which a server with accessible roots also reads.
  - macOS snapshot mounts are released on app or server shutdown and an hour after the last
    lookup. A pane still showing one after that hour has to look the versions up again.
  - Left as it is, by the owner's choice: shadow copies of local drives need an elevated process.
- 2026-12-24 claude: CI's Windows job now takes a real shadow copy and looks it up
  (`a_real_shadow_copy_holds_the_earlier_content`). File History and Time Machine stay unverified:
  neither can be set up on a runner.
- 2026-12-25 claude: **shadow copies of local drives never worked; fixed and passing on a Windows runner.**
  A drive's administrative share rejects `FSCTL_SRV_ENUMERATE_SNAPSHOTS` (error 1) and has no
  `@GMT-` paths (probed on CI's runner). Local drives now ask CIM (`Win32_ShadowCopy`) and reach
  each copy through a folder link (`local_shadows.rs`), removed on shutdown. Elevated processes
  only, as before. Network shares keep the FSCTL route, which no test reaches.
- 2026-12-25 claude: **File History on a network target looked in the wrong folder; network share
  and File History tests added, not yet run on Windows.**
  - The store is `TargetUrl` + `TargetBackupStorePath` as `Config1.xml` names it (a share has no
    `FileHistory` level); XML entities in names are decoded.
  - Tests: a whole File History lookup over a temporary layout (any Windows), and the real shadow
    copy is now also looked up through a network share.
  - Not testable here: Time Machine (needs a backup destination and, on some systems, Full Disk
    Access) and File History written by Windows itself (the runner is a Server). Manual check:
    Time Machine: `PROCYON_VERSIONS_PATH=<file> cargo test -p fm-vfs-local --lib real_system --
    --ignored --nocapture` on a Mac with a finished backup.
- 2026-12-25 claude: **Network shares never worked either; fixed, and verified on a Windows
  runner** together with the File History tests.
  - `DeviceIoControl` sends `FSCTL_SRV_ENUMERATE_SNAPSHOTS` as a device request, which a share
    refuses with "invalid function"; `NtFsControlFile` answers it.
  - Still open: Time Machine with a real destination, and File History written by Windows itself
    (manual checks only).
