# 0508 FTP and WebDAV: exact listings, implicit FTPS, large uploads

Status: done
Priority: medium
Subsystem: backend, remote
Depends on: 0494

## Context
- **FTP** supports passive mode and explicit FTPS, and lists with `LIST`. `LIST` output is
  server-specific text: timestamps lose the year for recent files and the seconds for all files,
  and names with leading spaces or non-ASCII characters are fragile. `MLSD`/`MLST` (RFC 3659) give
  exact, machine-readable facts and are supported by nearly every current server. Implicit FTPS
  (port 990) is not supported. `OPTS UTF8 ON` is not negotiated. There is one control connection,
  so parallel transfers are impossible.
- **WebDAV** streams uploads as one `PUT`. Behind common proxies (Cloudflare 100 MB, nginx
  `client_max_body_size`) and on Nextcloud/ownCloud with upload limits, large files fail. Nextcloud's
  chunked upload v2 (and ownCloud TUS) exists for this, also giving resumable uploads.

## Acceptance Criteria
- FTP: `FEAT` parsing; `MLSD`/`MLST` when advertised (falling back to `LIST`), `OPTS UTF8 ON`,
  `MFMT` for mtimes (0494), `HASH`/`XSHA256` when offered (0495); implicit FTPS as a connection
  option; a small connection pool (default 2) for parallel transfers.
- WebDAV: detect Nextcloud/ownCloud (`status.php` or capabilities); chunked upload v2 for files above
  a threshold, resumable after interruption; `X-OC-Mtime`; `OC-Checksum`. Plain servers keep the
  single `PUT`, with a clear error naming the size limit when a proxy returns 413.
- Fixture tests: MLSD parsing (including spaces and UTF-8), implicit FTPS handshake, chunked upload
  resume after a dropped chunk.

## Start here
- `crates/fm-vfs-ftp/src/provider.rs` (uses `LIST`), `crates/fm-vfs-webdav/src/provider.rs`.
- Fixtures in each crate's tests.

## Steps
1. FTP `FEAT` parsing into a capability set at connect.
2. `MLSD`/`MLST` listing when `MLST` is in `FEAT`: parse facts `type`, `size`, `modify`
   (YYYYMMDDHHMMSS[.sss] UTC), `perm`, `unique`; names after the first space. Keep `LIST` as fallback.
3. `OPTS UTF8 ON` when `UTF8` is in `FEAT`.
4. Implicit FTPS: new connection option; TLS on connect (port 990 default).
5. Connection pool (default 2) so two transfers run in parallel.
6. WebDAV: detect Nextcloud/ownCloud via `GET /status.php` (`productname`); for files ≥ 50 MiB use
   chunked upload v2 (`MKCOL /remote.php/dav/uploads/<user>/<id>`, `PUT` chunks of 10 MiB named
   `00001…`, `MOVE .file` to the destination with `OC-Total-Length`); resume by listing uploaded chunks.
7. Send `X-OC-Mtime` and read `OC-Checksum` there. A 413 from a plain server becomes "the server or a
   proxy refused a file of this size".

## Verify
- Tests: MLSD parsing with spaces and UTF-8 names; implicit FTPS handshake in the fixture; chunked
  upload resume after a dropped chunk.
- `cargo nextest run -p fm-vfs-ftp`, `-p fm-vfs-webdav`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the remote review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **FTP `MLSD` and `OPTS UTF8 ON` done; the rest open.** Status in-progress.
  - Listings use `MLSD` (exact size, UTC time to the second, names after the first space; the
    `cdir`/`pdir` lines are dropped) and fall back to `LIST` when the server answers 500/501/502/504;
    the refusal is remembered per connection. `OPTS UTF8 ON` is sent after login, its answer ignored.
    `inspect` benefits too since it lists the parent.
  - Tests (in-file FTP server): MLSD with a name holding spaces, an accented letter and CJK;
    `cdir`/`pdir` not listed; a server without MLSD lists with LIST, twice.
  - **Not done:** `FEAT` parsing (MLSD is tried instead of looked up); `MLST` for single entries;
    `HASH`/`XSHA256`; implicit FTPS; a connection pool (every call still opens a new control
    connection); all WebDAV work (Nextcloud detection, chunked upload v2, `X-OC-Mtime`,
    `OC-Checksum`, a clear 413 message).
- 2026-12-22 claude: **Done except `X-OC-Mtime`.**
  - FTP: `FEAT` is read once per connection (`MLST`, `UTF8`, `MFMT`, `HASH`); `MLSD` is skipped when
    `FEAT` lacks `MLST`; `MLST` answers a single `inspect`; `OPTS UTF8 ON` only when advertised (or
    `FEAT` unknown); `HASH`/`XSHA256`/`XSHA1`/`XMD5` give a native hash; implicit FTPS
    (`implicitTls` on the ftps connection, tick box in the editor, port 990, `connect_secure_implicit`);
    control connections are pooled (2, idle 30 s) and reused for small calls. Transfers keep their own
    connection. Real bug fixed on the way: paths were sent percent-encoded (names with spaces or
    accents failed on `MLST`/`RETR`); `Parsed::parse` now decodes.
  - WebDAV: `status.php` detection (`nextcloud.rs`, asked once per connection); files >= 50 MiB on a
    Nextcloud/ownCloud with Basic auth go through chunked upload v2 (`MKCOL`, 10 MiB chunks `00001…`,
    `MOVE .file` with `OC-Total-Length` and `OC-Checksum: MD5:`); a failed chunk is retried up to 3
    times after listing the upload folder (a chunk the server already holds is not resent); a failed
    upload deletes its folder. 413 now says "the server or a proxy refused a file of this size".
    `OC-Checksum` read already existed (0495). Fixture: `start_nextcloud`, request log,
    `drop_chunk_once`, `limit_put_size`.
  - Tests: FTP contract (FEAT/MLST, no MLSD without MLST, HASH, pool reuse, implicit TLS handshake,
    decoded names); WebDAV (6 chunks assembled and checksum sent, dropped chunk retried, plain server
    and small file keep single PUT, 413 message). nextest 2520 passed; clippy clean.
  - **Not done:** `X-OC-Mtime` on upload (the copy engine does not pass the source time into
    `open_write`; `set_modified_time` via PROPPATCH from 0494 sets it afterwards). Resume works within
    one upload (retry), not across app restarts (upload id is not persisted). Digest-auth connections
    and servers without `status.php` use the single `PUT`. No live Nextcloud test (no docker).
- 2026-12-24 claude: **done.**
  - Fixed: ordinary copies never used the chunked upload, because WebDAV did not ask the copy
    engine for the file size. The capability is now called `sized_upload`.
  - `X-OC-Mtime` is sent with a single `PUT` and with the chunk assembly
    (`WriteOptions::modified_unix_seconds`, filled by the copy engine).
  - Accepted: a resume works within one upload, not across restarts; Digest connections use the
    single `PUT`; not tried against a live Nextcloud.
