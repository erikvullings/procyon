# 0534 Previous versions: Time Machine, shadow copies, ZFS/Btrfs snapshots

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
