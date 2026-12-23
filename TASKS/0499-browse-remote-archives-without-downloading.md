# 0499 Browse remote archives without downloading them

Status: done
Priority: medium
Subsystem: backend, archives, remote
Depends on: 0493

## Context
`ArchiveFileSystemProvider::resolve` makes sure `archive_path` is "always a real local file": an
archive on SFTP, WebDAV, S3 or OneDrive is copied into the session cache before it can be listed.
Opening a 20 GB ZIP on a server to see what is inside downloads 20 GB first. ZIP keeps its central
directory at the end, 7z its header at the end, ISO its directory near the start, and every remote
provider here supports `read_range`.

## Acceptance Criteria
- ZIP, 7z (unencrypted header) and ISO archives on a provider with `RANDOM_ACCESS`/`read_range` are
  listed by reading only the directory structures (a seekable reader over `read_range` with a small
  block cache).
- Reading one entry fetches only its byte range (stored entries) or its compressed range.
- Formats that need a full pass (tar.gz, solid 7z, RAR) show a clear "downloading x of y to list
  this archive" progress with cancel, instead of a silent wait.
- The block cache is bounded and shared with nested archives (0320).
- Tests with the S3 and SFTP fixtures: listing a 1 GiB ZIP reads less than 1 MiB (counting reader).

## Start here
- `crates/fm-archive/src/lib.rs`: `ArchiveFileSystemProvider` and its `resolve` (copies remote
  archives to the session cache).
- `read_range` on providers: `crates/fm-vfs-sftp/src/provider.rs`, `fm-vfs-s3`, `fm-vfs-onedrive`.

## Steps
1. Add `RangeReader { provider, location, size, cache: LruCache<u64 /*block index*/, Bytes> }`
   implementing `Read + Seek` (blocking wrapper over async `read_range`, 256 KiB blocks, 64 blocks
   cache) in `crates/fm-archive/src/range_reader.rs`.
2. In `resolve`, for ZIP, unencrypted-header 7z and ISO on providers with `RANDOM_ACCESS`, open the
   reader over `RangeReader` instead of downloading.
3. Entry reads seek to the entry's local header and stream its compressed range.
4. For tar.gz, solid 7z and RAR keep the download, but report progress ("Downloading x of y to list
   this archive") through the operation/progress channel with cancel.
5. Count bytes read in tests with a counting provider wrapper.

## Verify
- Test with the S3 fixture: listing a 1 GiB ZIP (generated sparse fixture) reads < 1 MiB.
- `cargo nextest run -p fm-archive`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the archive review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **first slice done: ranged ZIP browsing; wiring and other formats open.** Status in-progress.
  - New `fm-archive/src/range_reader.rs`: `RangeReader` (blocking `Read + Seek` over a provider's
    `read_range`; 256 KiB blocks, 64-block LRU, cancellation, `RangeReadStats` counting requests
    and bytes; refuses providers without `RANDOM_ACCESS`), `list_remote_zip` and
    `read_remote_zip_entry`. `list_zip` was split so the same code lists a local file, a window
    or a range reader. A cancelled reader fails with a plain error (not `Interrupted`, which
    `read_exact` retries forever; that hung a test).
  - Tests (`tests/remote_zip.rs`, local provider as the ranged source): listing a 64 MiB stored ZIP
    reads under 1 MiB; reading one 16-byte entry reads under 2 MiB; a cancelled reader stops.
  - **Not done:** the archive provider is still path-based, so `resolve` is unchanged and nothing
    calls these functions yet (the remote-archive download lives outside `fm-archive`; hooking
    the `archive://` location of a remote file to `RangeReader` is the next step); 7z and ISO over
    ranges; streaming a compressed entry range (this reads the entry into memory with a limit);
    the "downloading x of y" progress with cancel for tar.gz/solid 7z/RAR; the block cache shared
    with nested archives; tests against the S3 and SFTP fixtures (the counting is done with the
    local provider); a 1 GiB fixture (64 MiB used to keep the test fast).
- 2026-12-21 claude: **remote ZIPs are browsable through the archive provider.**
  - Location form (as agreed): `archive://<percent-encoded provider URI>!/inner`, built by
    `fm_archive::remote_archive_root`; `fm-domain`'s `ParsedArchiveUri` accepts an encoded
    `scheme://` outer so `join`/`parent`/`name` work. Nested archives inside a remote archive are
    refused.
  - `ArchiveFileSystemProvider::with_remote_source(RemoteArchiveSource)`: `list`, `inspect`,
    `metadata`, `open_read` and `read_range` of a remote location go through `RangeReader`
    (listing reads the central directory only); everything else (`resolve`, writes) is
    unsupported, capabilities have no WRITE. `service/build.rs` hands it a snapshot of the other
    providers (no self-reference).
  - Frontend: Enter on a ZIP/CBZ/EPUB on any non-local provider opens the encoded root.
  - Tests: provider lists a remote zip and reads a byte range (local provider as the source),
    unsupported without a source, domain location algebra, frontend location mapping.
  - **Still open:** 7z and ISO over ranges; a remote entry is read whole into memory (limit
    256 MiB) rather than streamed; no progress/cancel UI for the full-pass formats (tar.gz, solid
    7z, RAR) which stay "not browsable remotely" instead of downloading; shared block cache
    between calls (each list/read builds a new reader); S3/SFTP fixture tests; a 1 GiB fixture;
    whether the provider's RANDOM_ACCESS check gives a friendly message for providers without it.
- 2026-12-21 claude: **stored remote ZIP entries stream from the provider.** `open_read` and
  `read_range` on a stored, unencrypted entry fetch the exact byte range from the remote provider
  (no memory copy, no size cap; test: a 300 MiB stored entry's last 4 bytes). Compressed entries
  are still inflated into memory (cap 256 MiB). Still open: 7z/ISO over ranges, shared block cache
  between calls, S3/SFTP fixture tests, friendly message without RANDOM_ACCESS.

- 2026-12-22 claude: **7z, ISO and tar over ranges, shared cache, S3 and SFTP tests done; progress UI open.**
  - `RangeReader` now reads through a shared, bounded `BlockCache` (128 blocks = 32 MiB, keyed by
    URI + size, entries trusted for 60 s); the archive provider owns one, so a listing and the
    following entry read (or several folders of the same archive) don't fetch twice. Test: a second
    reader on the same cache makes 0 requests.
  - Format sniffing (`detect_remote_format`: 7z, ZIP, ISO `CD001` at sector 16, tar plain or
    gz/bz2/xz/zstd/lz4 with `ustar` after decompression). 7z lists from its end header (unencrypted
    header; an encrypted header gives the usual credential error), ISO from its directory records
    (`containers::list_iso` is now generic over `Read + Seek`), tar streams through the file once
    without storing it (cancellable; a full pass, not a seek). Entry reads fetch what their format
    needs; ZIP stored entries still stream straight from the provider. Anything else says "cannot
    be browsed on the server; copy it to a local folder first". Frontend: remote Enter works for
    zip/cbz/epub/7z/iso/tar(.gz/.bz2/.xz/.zst/.lz4).
  - SFTP now advertises `RANDOM_ACCESS` (its `read_range` seeks; was under-advertised on purpose
    until a test needed it).
  - Tests: counting reader on 7z (16 MiB, listing < 1 MiB), ISO (32 MiB, < 1 MiB), tar.gz list/read/
    cancel; `fm-application/tests/remote_archive_s3.rs` lists a 24 MiB ZIP and 7z on the S3 fixture
    and a ZIP on the SFTP fixture reading < 1 MiB each, and reads one entry. 1 GiB fixture not used
    (24-64 MiB keeps tests fast; the byte count is what is asserted).
  - **Not done:** the "Downloading x of y" progress with cancel for tar.gz and RAR (tar streams
    with cancel but shows no progress; RAR and solid-7z-entry reads are not browsable remotely /
    read the folder streamingly); a remote entry from a compressed ZIP/7z/tar is still read whole
    into memory (cap 256 MiB); 7z entries in a solid folder decode everything before the entry;
    OneDrive/WebDAV fixtures not exercised (same `read_range` contract).
- 2026-12-23 claude: **progress and cancel for remote tar listings.**
  - A full pass publishes `archive.scanProgress` (bytes read, file size; one per MiB); the pane
    shows "Downloading x of y to list this archive" with Cancel. Cancel lists another folder on the
    same pane, which cancels the backend read (no new endpoint).
  - The last remote tar listing is kept for 5 minutes (URI + size), so opening folders inside it
    does not read the archive again.
  - Fixed: `..` at the root of a remote archive did nothing (`parentLocation` treated the encoded
    outer URI as a local path).
  - Checked in the browser with `fm-server` and a slowed WebDAV server: banner, cancel (requests
    stop), folders, leaving the archive. Not checked in the desktop app.
  - **Still open:** a compressed entry is read whole into memory (cap 256 MiB); opening or copying
    a tar entry is a full pass without progress; RAR is not browsable remotely; OneDrive fixture.
  - Seen on the way, not changed: the breadcrumb of a remote archive root shows the connection id,
    and the location editor does not accept a typed `webdav://` address.
- 2026-12-23 claude: **the open items of the entry above.**
  - Entries of a remote archive are decoded as they are read (bounded channel), not held in
    memory; stored ZIP entries and ISO files come as ranges from the provider. A full pass for a
    tar entry shows "Reading x of y from this archive" on the pane showing the archive.
  - Remote RAR (single volume) is listed and read through ranged reads.
  - A OneDrive fixture test covers listing and reading.
  - Typed `sftp://`, `webdav://`, … addresses are accepted by the location editor; breadcrumbs and
    the tab title of a remote archive use the server's path (clicking them went to local paths).
  - Review fixes: a remote 7z read decodes only the block holding the file; cached tar listings
    and blocks are keyed by the file's modification time too; a single-volume RAR read skips the
    files it does not need; password-protected remote archives say so.
  - **Still open:** multi-volume and password-protected remote archives; repeated `read_range` on
    a compressed entry decodes from the start each time; with two reads from one archive the
    reading banner can disappear briefly when the first ends.
- 2026-12-23 claude: **the rest of the open items; all acceptance criteria met.**
  - Split sets on a server (`.001`, spanned ZIP, multi-volume RAR) through the same naming rules
    as local ones (`volumes.rs` over a `Folder`).
  - Passwords for remote ZIP, 7z and RAR (kept for the session, never remembered on disk). The
    viewer now asks before any kind of preview, not only media.
  - Archives nested in a remote archive (the inner one is copied to the session cache).
  - A ranged read past the start decodes the entry once into the session cache.
  - Each pass has an id: the banner sums concurrent ones and Cancel stops them
    (`cancelOperation`); a cancelled read reports as cancelled.
  - S3 and SFTP fixtures list a 1 GiB ZIP reading under 1 MiB.
  - Checked in the browser against `fm-server` and a slowed WebDAV server. Not checked in the
    desktop app or on Windows (CI after the push).
