# 0448 Split and multi-volume archives

Status: partial (provider done; pane listing of parts not wired)
Priority: medium
Subsystem: backend
Depends on: 0076

## Context
Checked 2026-12-09: the archive provider (`fm-archive`) opens single-file ZIP, 7z, RAR and tar
families, including password-protected ZIP, 7z (contents or names encrypted) and RAR, but not
split archives. Arke reads `.7z.001`, `.zip.001` and `.zip` with `.z01` parts.

## Acceptance Criteria
- Byte-split sets (`name.7z.001`, `name.zip.001`, `name.001`…) open as one archive when the
  first part is entered; parts are read through one seekable concatenating reader.
- Spanned ZIP (`.z01`, `.z02`, …, `.zip`) opens read-only.
- Multi-volume RAR (`name.part1.rar`, or `.rar` + `.r00`) opens read-only through the `rars`
  volume API.
- A missing part gives a typed error naming the missing file; passwords work as for single
  files; extraction and the archive summary preview cover all three kinds.
- Only the first part shows as enterable; the other parts show as members of the set.
- Tests build each kind in code (7z/zip by splitting bytes, RAR with `rars::Builder::volume_size`).

## Implementation Notes
- About 17 call sites open archives by path in `crates/fm-archive/src/lib.rs`; introduce one
  `ArchiveSource` (single file or ordered parts) and route them through it rather than
  special-casing each format.

## Implementation Status
Done in `crates/fm-archive` (tests in `tests/split_archives.rs`, 14 cases):
- `src/volumes.rs` is the one module for sets: `classify(path)` (naming schemes, sibling probing,
  missing-part detection), `VolumeReader` (seekable concatenation, in-memory segments) and the
  spanned-ZIP central-directory rewrite. `lib.rs` routes through `open_archive_input` (ZIP, 7z) and
  `open_rar` (all volumes via `rars::volume_members` / `extract_volumes_to`).
- Byte splits (`.7z.001`, `.zip.001`, bare `.001`), spanned ZIP (`.z01` ... `.zip`, entered from
  either end; no ZIP64) and RAR (`.partN.rar`, `.rar` + `.r00`) list, extract, summarise and honour
  passwords. Sets are read-only (no write capability).
- A missing part is `VfsError::NotFound` whose location is the missing part's path (no new
  `VfsError` variant, to avoid touching every transport mapping).
- `fm_archive::volume_role(path)` returns `Standalone`, `FirstPart { parts }` or
  `FollowingPart { first }`; opening a following part through the provider fails naming the first.

Remaining: the directory listing (local provider / frontend table) does not yet call
`volume_role` to show only the first part as enterable and fold the others in as members; byte
splits of formats other than ZIP/7z (e.g. `.tar.gz.001`) and ZIP64 spanned sets are unsupported;
nothing was tried in the desktop app.
