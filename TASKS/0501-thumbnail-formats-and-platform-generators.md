# 0501 Thumbnails for HEIC, RAW, more video, rendered PDF and Office

Status: open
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
