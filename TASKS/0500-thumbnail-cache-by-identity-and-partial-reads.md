# 0500 Thumbnail cache keyed by identity, with partial reads

Status: done
Priority: high
Subsystem: backend, media, performance
Depends on: none

## Context
`ThumbnailService::thumbnail` reads the source file **in full** and then computes the cache key from
its bytes (`ThumbnailCache::cache_key(&source_bytes, size)`). So:
- A cache hit still reads every file completely. Scrolling back through 2 000 photos on a NAS or
  SFTP re-downloads all of them.
- Sources above `MAX_SOURCE_BYTES` (25 MB) get no thumbnail at all. That rules out nearly every
  video, RAW photos and large PNGs or panoramas.
- Videos and PDFs are read whole to decode one frame or one embedded image.
- The cache is capped at 200 MB, about 10 000 medium tiles, with no setting.

## Acceptance Criteria
- Cache key = (provider id, location, size class, file size, modification time, provider revision
  or ETag when available). A hit reads no source bytes. Content hashing stays only as a fallback for
  providers without a stable mtime.
- Partial reads:
  - JPEG/TIFF/RAW: use the embedded EXIF thumbnail or preview JPEG when it is large enough, with a
    range read of the first few hundred KB.
  - MP4/MOV: read the `moov` atom (start or end) and the first keyframe's range only.
  - PDF: read the first page's objects through ranges.
- No hard size cap for formats with partial reads; the cap stays for formats that need full
  decoding, and becomes a setting.
- The cache size becomes a setting (default 1 GB), with LRU eviction and "clear thumbnail cache".
- Pending thumbnail requests for rows that scrolled out of view are cancelled (frontend already
  virtualises; the backend should drop the work).
- Tests: a second request reads 0 bytes (counting provider); a 2 GB MP4 fixture gets a thumbnail
  reading < 5 MB; changing mtime invalidates.

## Start here
- `crates/fm-application/src/media/thumbnails.rs`: `ThumbnailService::thumbnail` (reads the whole
  file, then `cache_key(&source_bytes, size)`), `MAX_SOURCE_BYTES`.
- `crates/fm-metadata/src/cache.rs`: `ThumbnailCache`.
- `crates/fm-metadata/src/thumbnail.rs`, `crates/fm-metadata/src/video.rs`: decoders.
- Server route: `apps/fm-server/src/routes/thumbnails.rs`.

## Steps
1. Test first with a counting provider: the second thumbnail request for the same file reads 0
   bytes. Fails today.
2. New key: `ThumbnailKey { provider_id, location, size_class, length, modified_ms, revision:
   Option<String> }` hashed with BLAKE3. Use it before reading any bytes. Fall back to content hash
   only when `modified` is missing.
3. JPEG/TIFF/RAW: read the first 512 KiB with `read_range`, parse EXIF with `kamadak-exif` (already a workspace dependency) for the embedded thumbnail/preview; use it if its long side ≥ the requested size.
4. MP4/MOV: read the first 64 KiB and the last 64 KiB to find `moov`; read the first keyframe's
   sample range only; decode.
5. For formats that still need the full file, keep the cap but make it a setting
   `thumbnails.max_source_mb` (default 25).
6. Cache size setting `thumbnails.cache_mb` (default 1024) with LRU eviction; "Clear thumbnail cache"
   in settings.
7. Cancel pending backend work when the frontend aborts a request (pass an abort signal through the
   client; the server/Tauri command drops the future).

## Verify
- `cargo nextest run -p fm-application thumbnails`, `-p fm-metadata`
- Test: a 2 GB sparse MP4 fixture (moov at start) gets a thumbnail reading < 5 MB.
- `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the thumbnail review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **identity key done; partial reads and settings open.** Status in-progress.
  - `ThumbnailCache::identity_key(location, length, mtime_ms, revision, size)` (SHA-256, fields
    length-prefixed, `id-` prefix). `ThumbnailService::thumbnail` inspects a plain file with a known
    extension first and, with size and mtime, answers a hit without reading any source byte.
    Folders, unknown extensions and providers without size or mtime keep the content key.
  - Tests: a hit still serves after the file was replaced by garbage with the same size and time
    (so nothing was read); a new mtime misses; key unit test over every field.
  - Default cache budget raised from 200 MB to 1 GiB (constant, not yet a setting).
  - **Not done:** provider revision/ETag in the key (passed as `None`: `EntrySummary` has none);
    partial reads (EXIF preview, MP4 `moov`, PDF first page) and lifting the 25 MB cap for them;
    settings `thumbnails.max_source_mb` and `thumbnails.cache_mb`, "Clear thumbnail cache"; true LRU
    (eviction is still oldest-written, not oldest-read); cancelling backend work for scrolled-out
    rows.
- 2026-12-21 claude: **true LRU.** `ThumbnailCache::get` now refreshes the entry's modification time
  on a hit, so eviction removes the least recently used entry, not the oldest written. Test:
  `reading_an_entry_protects_it_from_eviction`. Still open: provider revision/ETag in the key,
  partial reads, the two settings and "Clear thumbnail cache", cancelling work for scrolled-out rows.
- 2026-12-21 claude: **embedded previews, settings, clear cache.**
  - `fm-metadata/embedded_thumbnail.rs`: `thumbnail_from_embedded_preview` reads the EXIF
    thumbnail of a JPEG from its first 512 KiB (`EMBEDDED_PREVIEW_PREFIX_BYTES`), applies the
    photo's orientation, and is used only when the preview is at least as big as the tile.
    `ThumbnailService` tries it (range read, `read_file_prefix` fallback) for `.jpg`/`.jpeg`
    after an identity-key miss; a JPEG over the size cap with a big enough preview now gets a
    tile reading only the prefix (test pads a file past 25 MB).
  - Settings `thumbnailMaxSourceMib` (default 25, floor 1) and `thumbnailCacheMib` (default 1024,
    floor 16) in `fm-settings`, DTO, mapping, applied at start and on every settings update
    (`ThumbnailService::configure`; `generate_*_thumbnail_within` take the limit). Settings page
    has both fields and a "Clear thumbnail cache" button (`DELETE /api/v1/thumbnails`,
    `clearThumbnailCache`, Tauri `clear_thumbnail_cache`, mock), 8 locales.
  - **Still open:** provider revision/ETag in the key (`EntrySummary` has none); MP4 `moov`
    and PDF partial reads (video and PDF still read whole, up to the setting); TIFF/RAW previews;
    cancelling backend work for scrolled-out rows (the frontend aborts the request; the server
    keeps generating; the generation permit is held per request).
- 2026-12-27 claude: **finished.**
  - Revision: `FileSystemProvider::identity` (size, mtime, revision in one request). S3 (`HEAD`,
    ETag), WebDAV (`PROPFIND` depth 0, getetag), OneDrive (cTag), Google Drive (md5), Dropbox
    (content_hash) override it. Key: provider id, location, size class, length, mtime, revision.
  - Partial reads (`media/thumbnail_partial.rs`, over `fm_archive::RangeReader`, 64 MiB budget, no
    size cap): MP4/MOV (`moov` plus one keyframe), PDF (`fm-metadata/pdf_partial.rs`: xref tables
    and streams, object streams, largest image of page 1; damaged or encrypted files fall back to a
    capped full read), TIFF/DNG/CR2/NEF/NRW/ARW/SR2/PEF/ORF/RAF embedded preview
    (`raw_preview.rs`). Without random access the full read and its cap still apply.
  - Cancelling: a dropped request leaves the queue and stops its reads; a running decode keeps its
    slot until done. HTTP relies on hyper dropping the handler when the browser aborts (not tested
    over a socket); desktop has `cancel_thumbnail` with a per-call request id.
  - Fixed: the JPEG preview range read downloaded online-only cloud placeholders; video decoding
    read every sample until one decoded.
  - The desktop command wiring was committed inside the 0540 commit (shared working tree).
  - For 0501: CR3 and decoding a TIFF without an embedded JPEG are not done; RAW preview
    extraction (0501 step 4) is. For 0502: `raw_preview.rs` finds the embedded JPEGs but returns
    only thumbnails.
- 2026-12-28 claude: **review fixes.**
  - Failures (`NotFound`) are remembered per identity key in memory (4096 entries, 10 minutes;
    cleared with the cache or a settings change). Online-only refusals and platform timeouts are not.
  - A platform timeout (`PlatformError::TimedOut`) no longer caches the weaker fallback.
    Cache generation is now `v3`.
  - Folder covers skip cloud-only tracks; a link to a cloud-only file is not followed into it.
  - A panicking decoder or tag reader is "no thumbnail", not an internal error.
  - `media/thumbnails.rs` split: `thumbnails/{sources,failures,platform,tests}.rs`.
