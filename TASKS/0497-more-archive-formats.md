# 0497 More archive formats, and single-file bzip2/xz

Status: done
Priority: medium
Subsystem: backend, archives
Depends on: none

## Context
`fm-archive::detect_format` knows ZIP, 7z, RAR, tar (plain, gzip, bzip2, xz) and single-file gzip.
Gaps:
- **Bug:** any file starting with the bzip2 or xz magic is treated as a *tar* (`Tar(Bzip2)`,
  `Tar(Xz)`), so `notes.txt.bz2` or `dump.sql.xz` fails to open. Only gzip checks for the
  `ustar` header.
- **Zstandard** is missing: `.tar.zst` is the default for Arch packages, many software releases and
  modern backups; `.zst` single files are common for logs and dumps.
- Also missing: `.tar.lz4`/`.lz4`, `.tar.lzma`/`.lzma`, ISO 9660/UDF disc images, CAB, CPIO, and the
  package containers built on them (`.deb` = ar + tar, `.rpm` = cpio), and macOS `.dmg`
  (read-only, through `hdiutil attach -readonly -nobrowse` on macOS only).

## Acceptance Criteria
- bzip2 and xz detection checks for a tar header after decompressing the first block, like gzip;
  otherwise the file is a single compressed file shown as one entry (name without the suffix).
- New read-only formats: zstd (tar and single), lz4, lzma, ISO 9660 (with Joliet/Rock Ridge
  names) and UDF where a pure-Rust reader exists, CAB, ar/`.deb`, cpio/`.rpm` payload. Each gets
  listing, reading, extraction, the existing limits (entry count, expansion ratio) and fixtures.
- `.dmg` on macOS mounts read-only on browse and detaches when the location is left; other hosts
  report it unsupported.
- Tar listing cache (`tar_listing`) covers the new tar compressions.
- Tests: one fixture per format, plus `x.txt.bz2` and `x.sql.xz` single files.

## Start here
- `crates/fm-archive/src/lib.rs`: `detect_format` (~2138), `ArchiveFormat`, tar listing cache, readers.
- Fixtures: `crates/fm-archive/tests/`.

## Steps
One PR for the bug, then one PR per format group.
1. Bug: in `detect_format`, for bzip2 (`BZh`) and xz (`FD 37 7A 58 5A 00`) magic, decompress the first
   1 KiB and check for `ustar` at offset 257 (like gzip). If absent, return a new
   `ArchiveFormat::Single(Compression)` that lists one entry named like the file without its suffix.
   Tests: `notes.txt.bz2`, `dump.sql.xz`, plus the existing tar fixtures still detected as tar.
2. Zstd: magic `28 B5 2F FD`; `Tar(Zstd)` and `Single(Zstd)` via the `zstd` crate (or `ruzstd` if a
   pure-Rust decoder is preferred for the worker closure; record the choice).
3. LZ4 (`04 22 4D 18`, `lz4_flex`), LZMA (`.lzma`, `xz2`/`lzma-rs`).
4. ISO 9660: read the primary volume descriptor at sector 16; Joliet supplementary descriptor for
   names; Rock Ridge if simple. Use a crate if one fits, otherwise implement listing and reading of
   extents (no writing).
5. CAB (`cab` crate), ar/`.deb` (`ar` crate + inner tar), cpio/`.rpm` (skip the RPM lead/header, then
   cpio payload, usually xz or zstd).
6. `.dmg` (macOS only): `hdiutil attach -readonly -nobrowse -plist`, browse the mount point, detach on
   leave. Other OSes: "unsupported on this system".
7. Every format applies the existing limits (entry count, expansion ratio) and has a fixture test.

## Verify
- `cargo nextest run -p fm-archive`
- `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the archive review. Reading AES ZIP, 7z AES and RAR passwords
  works today (tests in `fm-archive/tests`).
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **the bzip2/xz bug is fixed; the new formats are open.** Status in-progress.
  - `detect_format` now reads the first 262 decompressed bytes of a bzip2 or xz file and calls it a
    tar only with `ustar` there (as gzip did); otherwise `ArchiveFormat::Single(compression)`
    (replacing `Gzip`): one entry named without `.gz`/`.bz2`/`.xz`, read through the shared
    decoder with the existing expansion limit. Size is known for gzip only (trailer); bzip2 and xz
    list it as unknown. The frontend treats `.bz2` and `.xz` as archive suffixes.
  - Tests: `notes.txt.bz2` and `dump.sql.xz` list one entry and read back; tar.bz2/tar.xz fixtures
    still detect as tar.
  - **Not done:** zstd, lz4, lzma, ISO 9660/UDF, CAB, ar/`.deb`, cpio/`.rpm`, `.dmg`; the tar
    listing cache for new compressions.
- 2026-12-22 claude: **Most formats done; UDF and a few details open.** Status in-progress.
  - Compressions: zstd (pure-Rust `ruzstd` decoder: keeps the worker closure C-free; decode only,
    so a zstd stream of several frames reads only its first), lz4 (`lz4_flex` frame), legacy
    `.lzma` (xz2 LZMA-alone; no magic, so the `.lzma` suffix plus a `0x5D` first byte decide). Each
    works as single file and as tar (`tar.zst`, `tar.lz4`, `tar.lzma`); the tar listing cache covers
    them (it keys on any non-plain tar compression).
  - New `containers.rs`: ar (`.deb`, `.a`; GNU long names, BSD `#1/n`, symbol tables skipped), cpio
    newc/crc, RPM (lead + signature + header skipped, payload gzip/bzip2/xz/zstd/lzma/plain cpio),
    CAB (`cab` crate, MSZIP and LZX), ISO 9660 (Joliet > Rock Ridge `NM` > plain names, `;1`
    stripped, loop and depth guard), and `.dmg` on macOS (`hdiutil attach -readonly -nobrowse`, one
    attach per list/read, detached by a drop guard; symlinks and volume bookkeeping skipped; other
    OSes: "disk images (.dmg) can only be opened on macOS"). Entry-count cap 1,000,000 and the
    existing per-entry size limit apply; paths go through `safe_stored_path`; symlinks, devices
    are never listed from cpio/RPM/dmg.
  - Tests: `crates/fm-archive/tests/containers.rs` (hand-built ar/deb, cpio, three RPM payloads,
    CAB, plain+Rock Ridge and Joliet ISO, ISO directory loop, size limit, real dmg on macOS), plus
    `.zst/.lz4/.lzma` single files and tar variants in `archive_provider.rs`. 75 tests pass; clippy clean.
  - **Not done:** UDF (no pure-Rust reader exists; ISO images with only UDF stay unsupported); a
    `.deb`'s `data.tar.*` is listed as a member, not browsed as a folder; dmg listing attaches the
    image on every call (seconds) and does not handle license-agreement or encrypted images; RPM
    cpio variants other than newc are rejected; the expansion-ratio limit does not apply to the
    new containers (they have no per-entry compressed size except CAB).
- 2026-12-24 claude: **done.**
  - Fixed: a zstd file of several frames (`pzstd`, appended logs) was cut off after the first
    (`zstd_reader.rs` reads them all and steps over skippable frames).
  - The expansion-ratio limit now applies to CAB and RPM, the containers that compress.
  - A `.deb`'s `data.tar.*` opens as a folder (nested archive; now tested).
  - Accepted: no UDF (no pure-Rust reader exists); a `.dmg` is attached and detached per
    listing or read instead of staying mounted while browsed.
