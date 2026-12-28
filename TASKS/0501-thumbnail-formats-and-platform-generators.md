# 0501 Thumbnails for HEIC, RAW, more video, rendered PDF and Office

Status: done
Priority: medium
Subsystem: backend, media, platform
Depends on: 0500

## Context
The thumbnail pipeline is pure Rust and provider-agnostic, which is good for remote files, but it
covers few formats: images `jpg, jpeg, png, gif, webp, ico`; video `mp4, m4v, mov` (H.264 first
frame); PDF only via an *embedded image*, so text PDFs get none. Missing are the formats people
actually keep: HEIC/HEIF (every iPhone photo), AVIF, TIFF, BMP, RAW (CR2/CR3, NEF, ARW, DNG, RAF,
ORF), PSD, SVG; HEVC video, MKV, WebM, AVI; rendered PDF pages; Office documents. The platform
adapters have a `thumbnail` method (Windows implements it via the shell; macOS delegates to the
fallback), but `media/thumbnails.rs` never calls the platform adapter.

## Acceptance Criteria
- Pure Rust where good crates exist: TIFF, BMP, AVIF (if decode is affordable), SVG (`resvg`),
  RAW via embedded preview extraction (0500's partial reads), PSD composite image.
- For local files, a platform generator first where it adds formats: macOS `QLThumbnailGenerator`
  (HEIC, RAW, Office, PDF pages, video of any codec the system has), Windows
  `IShellItemImageFactory` (already implemented in the adapter), Linux `ffmpegthumbnailer` or the
  freedesktop thumbnailers if installed. Remote files keep the pure-Rust path.
- PDF first page rendered (pdfium where bundled, else platform), not only embedded images.
- HEIC on hosts without a platform decoder: decode via `libheif` if it ships with the app, else the
  embedded HEIC thumbnail item.
- Each format has a fixture and a test; unsupported formats keep the icon without errors in the
  log.

## Start here
- `crates/fm-metadata/src/thumbnail.rs` (`SUPPORTED_IMAGE_EXTENSIONS`), `crates/fm-metadata/src/video.rs`.
- `crates/fm-application/src/media/thumbnails.rs` (dispatch by type).
- Platform hook: `PlatformAdapter::thumbnail` in `crates/fm-platform/src/adapter.rs`; macOS delegates
  to the fallback (`crates/fm-platform-macos/src/lib.rs` ~724); Windows implements it.

## Steps
One PR per group.
1. Call the platform adapter first for **local** files in `thumbnails.rs`; if it returns an error or
   empty bytes, continue with the Rust decoders.
2. macOS: implement `thumbnail` with `QLThumbnailGenerator` (via `objc2` bindings, synchronous wait
   with a 5 s timeout) instead of delegating.
3. Linux: if `ffmpegthumbnailer` is on `PATH`, use it for videos; otherwise skip.
4. Pure Rust additions: TIFF and BMP (`image` crate features), SVG (`resvg`, size-capped), PSD
   composite (`psd` crate), RAW embedded preview (from 0500's EXIF path).
5. PDF first page: `pdfium-render` exists only behind the semantic worker's experimental feature, so
   do not depend on it here. Use the platform path (macOS QuickLook from step 2, Windows shell);
   other hosts keep the embedded-image path.
6. HEIC without platform support: extract the embedded thumbnail item from the HEIF container
   (`iloc`/`iinf` boxes) and decode it as HEVC only if a decoder is present; otherwise keep the icon.
7. Add a fixture and test per format; unsupported formats return "no thumbnail" without logging an
   error.

## Verify
- `cargo nextest run -p fm-metadata`, `-p fm-application thumbnails`, `-p fm-platform-macos` (macOS CI)
- `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the thumbnail review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-27 claude: **done.** Platform first for local files of HEIC/AVIF, RAW (not plain TIFF),
  PSD, PDF, video and Office (`media/thumbnails/platform.rs`), then our own decoders.
  - macOS: `QLThumbnailGenerator`, thumbnails only, 5 s timeout. Tested with HEIC, AVIF, DOCX
    fixtures and a text PDF (`fm-platform-macos/tests/thumbnails.rs`).
  - Windows: `IShellItemImageFactory`. The adapter did **not** have it, contrary to this file.
    Type-checked and linted by cross-compiling; its test runs only in Windows CI.
  - Linux: `ffmpegthumbnailer` if on `PATH` (tested with a stand-in script, not the real program).
    Other freedesktop thumbnailers are not used.
  - Rust: TIFF, BMP, SVG (`resvg`, 2 MiB, no text, no external or embedded images), PSD/PSB
    composite (own reader, not the `psd` crate: rows are seeked and subsampled), CR3
    `THMB`/`PRVW` previews.
  - HEIF without a platform: only a `jpeg` item or the Exif thumbnail. There is no HEVC/AV1 decoder
    and no `libheif`, so an ordinary iPhone HEIC and AVIF keep the icon on Linux (and on Windows
    without the codec extensions).
  - MKV, WebM, AVI, Office: platform only; remote files keep the icon.
  - Fixed: a small file declaring enormous dimensions was decoded without a memory bound; 16-bit
    images failed to encode as tiles.
  - For 0502: `decode_psd_composite(reader, None)` gives the full picture. RAW and HEIF here return
    thumbnails only; full-size previews are still to do (CR3's is a media track).
- 2026-12-28 claude: **parser hardening** (review findings).
  - HEIF: `iloc` without lengths or with over 16k extents is refused; at most 32 items and 48 MiB
    are read for previews, two candidates kept.
  - MP4 (`fm-metadata/mp4_guard.rs`): box tree checked before `mp4` 0.14 parses it (size-0 child
    looped forever; some payloads were allocated from a declared size); user data, metadata, audio
    and text sample entries hidden; parsing stops after the index; read/seek budget; sample
    lookups checked (zero samples per chunk, ids past the last sample). Accepted all 201 local
    movies the crate itself accepts. Fragmented files: only the first fragment is parsed.
  - SVG: drawings with filters keep their icon; rendering is abandoned after 5 s, at most 6 render
    threads alive (a thread cannot be killed).
- 2026-12-28 claude (review fix): a fragmented MP4 was read only up to its first `moof`, so no
  thumbnail when audio came first. The walk now goes on to a fragment with video samples (16 MiB of
  fragment indexes at most), and no frame rate is reported for fragmented files. Not tried on a
  real recording; the `mp4` crate still ignores `trun` data offsets, so only a `tfhd` base offset
  locates a fragment's samples.
- 2026-12-28 claude (review fix): an SVG that missed its deadline or found every render slot busy
  was remembered as having no thumbnail for 10 minutes. It is now `ThumbnailError::Unfinished`,
  which is answered as not found but not remembered.
