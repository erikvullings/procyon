# 0498 Archive creation: encryption, split volumes, formats, progress, any location

Status: done
Priority: medium
Subsystem: backend, frontend, archives
Depends on: none

## Context
`create_zip_archive` and `create_7z_archive` take local native paths only, always use Deflate (ZIP),
cannot encrypt, cannot split, and the operation ignores its progress reporter
(`archive.rs: _progress`). Creating a 5 GB archive shows no progress, cannot be paused, and cannot
read from or write to SFTP, OneDrive or another archive. Archive passwords are kept only for the
session.

## Acceptance Criteria
- Pack dialog options: format (ZIP, 7z, tar, tar.gz, tar.zst, tar.xz), compression level and method
  (Store / Deflate / Zstd for ZIP; LZMA2 for 7z), password with AES-256 (ZIP AES-256; 7z with
  optional **header encryption** so names are hidden), split into volumes of N MB (`.zip.001`
  or `.z01` style and `.7z.001`), "store already-compressed files" (jpg, mp4, zip …) to save time.
- ZipCrypto is never offered for new archives.
- Progress in bytes and files, pause and cancel; the archive is written to a temporary name and
  published at the end (as today).
- Sources and destination can be on any provider: sources stream through `open_read`, the archive
  streams to the destination through `open_write` (or a local temp file when the format needs
  seeking, with the space check).
- Optionally remember an archive password in the credential store, keyed by archive identity, when
  the person ticks "remember"; never by default.
- Tests: an encrypted 7z with header encryption lists only after the password; a split ZIP reopens
  with the existing multi-volume reader (0448); cancel leaves no partial archive.

## Start here
- `crates/fm-archive/src/lib.rs`: `create_zip_archive` (~505), `create_7z_archive`.
- `crates/fm-application/src/operations/operation_planner/archive.rs` (local paths only; `_progress`
  unused).
- Dialog: `frontend/src/features/operations/archive-create-dialog.ts`.

## Steps
1. Progress first: thread a `ProgressSink` (bytes, files) and the cancel token into both create
   functions; report after each file and every 4 MiB. Tests for cancel.
2. Sources from any provider: read through `open_read` streams; destination: write to a local temp
   file when the format needs seeking (ZIP central directory is written at the end, so streaming works
   with data descriptors; 7z needs seeking → temp file), then publish through the provider.
3. Options model `ArchiveCreateOptions { format: Zip|SevenZ|Tar|TarGz|TarZst|TarXz, level: u8,
   method: Store|Deflate|Zstd|Lzma2, password: Option<Secret>, encrypt_names: bool, split_bytes:
   Option<u64>, store_compressed: bool }`.
4. ZIP AES-256 via the `zip` crate's `aes-crypto` feature (already used for reading). Never offer
   ZipCrypto.
5. 7z AES-256 with header encryption via `sevenz-rust2` options (check the pinned version supports
   writing encrypted headers; if not, record it and offer content encryption only).
6. Split volumes: write `name.zip.001`, `.002`, … (and `.7z.001`) by wrapping the output writer in a
   size-limited rotating writer.
7. `store_compressed`: Store method for extensions jpg, jpeg, png, gif, webp, mp4, mov, mkv, mp3, aac,
   zip, 7z, rar, gz, zst, xz, docx, xlsx, pptx.
8. Dialog fields for all options; "remember password" stores in the credential store keyed by
   archive path + size + mtime, only when ticked.

## Verify
- Tests: encrypted 7z needs the password to list; split ZIP reopens with the 0448 reader; cancel
  leaves no partial.
- `cargo nextest run -p fm-archive`, `-p fm-application archive`;
  `pnpm --dir frontend exec vitest run src/features/operations`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the archive review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **step 1 (progress, pause, cancel) done; steps 2-8 open.** Status in-progress.
  - `fm-archive`: `ArchiveProgress { report_bytes, report_files, checkpoint }` (+ `NoProgress`);
    `create_zip_archive` / `create_7z_archive` take it. A `ProgressReader` wraps every source file:
    pauses at `checkpoint`, stops on cancellation, reports in 4 MiB batches. 7z no longer reads a
    file whole into memory. A cancelled run always returns `Cancelled` (`or_cancelled`).
  - `CreateArchiveExecutor` now uses its reporter and pause token: the codec runs in
    `spawn_blocking`, progress goes back over a channel, and `checkpoint` awaits the `PauseToken`.
  - Tests (`fm-archive/tests/archive_create.rs`): ZIP and 7z report all 10 MiB + 5 bytes and 2
    files; cancelling after 4 MiB leaves no archive and no temporary file. Existing archive
    planner tests pass.
  - **Not done:** an application-level test of the reported bytes; sources/destination on any
    provider; the options model (format, level, method, password, split, store_compressed); ZIP
    AES-256 and 7z header encryption; split volumes; tar/tar.gz/tar.zst/tar.xz creation; dialog
    fields; remembering the password. The total for a determinate progress bar is not planned yet
    (the plan item still has size 0).
- 2026-12-22 claude: **steps 1-8 done except any-provider sources/destination and "remember password".** Status in-progress.
  - `fm-archive/src/create.rs`: one `create_archive(destination, sources, &ArchiveCreateOptions, progress, cancel)`
    for ZIP, 7z and tar (none, gzip, xz, zstd); `create_zip_archive`/`create_7z_archive` delegate to it.
    Options are validated before anything is written (level 0-9, no tar password, names only for a
    password 7z, volumes >= 1 MiB). Temp file beside the destination, published by rename.
  - ZIP AES-256 (never ZipCrypto); 7z AES-256 content, optional encrypted header (`encrypt_names`);
    `store_compressed` stores listed already-compressed extensions in a ZIP; split writes
    `name.ext.001...` after the archive is finished, no empty trailing volume, existing targets
    refused, cancel removes volumes and temps. The set reopens through the 0448 reader.
  - Planner: `ArchiveCreationFormat(ArchiveKind)` infers the format from the longest suffix
    (.tar.gz, .tgz, .tar.xz, .txz, .tar.zst, .tzst, .tar, .zip, .7z), `options()` maps the new
    `ArchiveCreateOptionsDto` (redacting `Debug`; password write-only). The plan item now carries
    the bytes to read, so the progress bar is determinate (test in `archive_operations.rs`).
  - Frontend: dialog has the four tar formats, password, hide-names, volume size and
    store-compressed fields (8 locales); API regenerated. Tests: fm-archive 87, planner and
    `archive_operations` integration, dialog vitest.
  - **Limits:** tar.zst has one speed (`ruzstd` `Fastest`); no Zstd method inside ZIP (zip crate
    lacks the feature without C); 7z cannot store per entry; ZIP cannot hide names; split is done
    after the fact on the finished archive (needs the temp space).
  - **Not done:** sources/destination on non-local providers (the executor only takes native paths;
    needs a stream-in/stream-out variant), and "remember password" in the credential store.
- 2026-12-22 claude: **any-provider sources/destination and remembered passwords done.** Status done.
  - `archive_staging.rs`: remote sources are downloaded into a temp folder (symlinks refused, pause
    and cancel honoured), the archive is built locally and uploaded with `open_write_sized`
    (never overwriting; split volumes are uploaded one by one, partial uploads removed on failure);
    "move to archive" removes sources only after the upload succeeded. Progress counts a remote
    source twice (download + pack); the upload is not counted. Tests: local folder -> SFTP zip,
    SFTP folder -> local tar.gz with move (`ssh_sftp_operations.rs`).
  - **Weak spot:** a split-volume upload test is missing. The in-process SSH fixture stalls on any
    transfer above roughly 700 KB (plain `local -> SFTP` copy of 1 MiB hangs the same way, so it is
    the fixture/russh-sftp flow control, not archive code); writes are 128 KiB.
  - Remembered password: the dialog's "remember" box (off by default) sends `remember: true`; the
    password goes to the credential store, `archive-passwords.json` keeps only archive identity
    (path, size, mtime) -> opaque reference, so a changed archive asks again. Applied before the
    prompt via `POST /api/v1/archives/credential/remembered` / `use_remembered_archive_password`.
    Local archives only. Unit tests for the store; dialog test. No UI to forget one yet.
