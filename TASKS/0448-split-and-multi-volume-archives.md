# 0448 Split and multi-volume archives

Status: done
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

Follow-up (also done):
- Listings fold sets: `fm_archive::listing_role` (`Standalone` / `Leader { parts }` / `Folded`) is
  applied in `fm-application` (`service/volume_sets.rs`, called from `enrich_snapshot`, so it
  covers list, refresh and navigate; `fm-vfs-local` stays free of `fm-archive`). Later parts are
  dropped, the leader (first part; the `.zip` for a spanned ZIP) shows the summed size and newest
  mtime, and known entry counts are adjusted. Sets with a missing part stay visible as plain
  files. `EntrySummary` has no part-count field, so the count is not shown. There is no raw-parts
  flag; parts are always folded. Incremental watch deltas are not folded.
- Byte-split `.tar`, `.tar.gz`, `.tar.bz2`, `.tar.xz` read through `VolumeReader` (the tar path has
  no zstd support to extend).
- The extraction-cache key covers size and mtime of every part.

Not supported: ZIP64 spanned sets, byte splits of a bare `.gz`. Not tried in the desktop app.
