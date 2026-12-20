# 0508 FTP and WebDAV: exact listings, implicit FTPS, large uploads

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the remote review.
