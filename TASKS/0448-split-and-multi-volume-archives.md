# 0448 Split and multi-volume archives

Status: open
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
