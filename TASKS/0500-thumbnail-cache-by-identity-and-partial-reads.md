# 0500 Thumbnail cache keyed by identity, with partial reads

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the thumbnail review.
