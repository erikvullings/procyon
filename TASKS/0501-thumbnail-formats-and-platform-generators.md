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

## Agent Notes
- 2026-12-20 claude: drafted from the thumbnail review.
