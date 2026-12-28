# 0502 Viewer renditions for images the web view cannot show

Status: done
Priority: medium
Subsystem: backend, frontend, media
Depends on: 0501

## Context
The F3 viewer and lightbox display images with the web view's own decoder. WebKit on macOS shows
HEIC and TIFF; Chromium (the HTTP host in a browser), WebView2 on Windows and WebKitGTK on Linux do
not, and none of them shows RAW or PSD. The same photo opens on a Mac and shows a broken image on
Windows, against the parity rule (spec rule 9).

## Acceptance Criteria
- A backend rendition endpoint: for image types the client reports it cannot decode (feature
  detection at startup), the backend returns a full-resolution or screen-sized JPEG/PNG/WebP
  rendition, with EXIF orientation applied and colour converted to sRGB (ICC profile honoured).
- RAW: the embedded full-size preview by default; optional demosaic later.
- Renditions are cached like thumbnails (0500) and capped in size.
- Zoom to 100 % requests a full-resolution rendition, lazily.
- Tests: HEIC, TIFF (16-bit and CMYK), DNG and PSD fixtures render in the mock and HTTP runtimes.

## Start here
- Viewer: `frontend/src/features/preview/file-viewer-controller.ts`, lightbox files in
  `frontend/src/features/preview/`.
- Backend media routes: `crates/fm-application/src/media/preview.rs`, `apps/fm-server/src/routes/`.

## Steps
1. At startup, detect which image types the web view decodes: create `Image` objects from tiny
   embedded HEIC, TIFF, AVIF samples (base64 in the code) and record success per type in the
   runtime capabilities.
2. Backend endpoint `image_rendition(location, max_px: Option<u32>, format: Jpeg|Png|Webp)`: decode
   with the 0501 decoders, apply EXIF orientation, convert to sRGB using the embedded ICC profile
   (`lcms2` or `qcms`; record the choice), encode, cache like thumbnails.
3. The viewer requests a rendition for types the web view cannot decode; screen-sized first, full
   resolution when zooming to 100 %.
4. RAW: use the embedded full-size JPEG preview; no demosaicing.

## Verify
- Tests: HEIC, 16-bit TIFF, CMYK TIFF, DNG and PSD fixtures produce renditions of the right size and
  orientation.
- `cargo nextest run -p fm-application preview`; `pnpm --dir frontend exec vitest run
  src/features/preview`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the viewer review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: **done**, with the HEIC limit below.
  - `fm-metadata`: `rendition.rs` (TIFF incl. 16-bit and CMYK, PSD/PSB, RAW, HEIF) and `color.rs`.
    Colour management is `moxcms` (pure Rust, already in the tree through `image`), not `lcms2`/`qcms`.
    RAW gives the largest embedded JPEG, CR3's media track included; no demosaicing.
  - `fm-application/media/rendition.rs`: provider preview for screen size (OneDrive), then the
    platform decoder for HEIF/AVIF (non-local files through a private temporary copy, never a vault's),
    then our readers over ranged reads. Cloud placeholders are refused. 2 at a time, 512 MiB of
    source, 16384 px / 100 MP out; cached in the thumbnail cache (results over a quarter of it are not).
  - `GET /api/v1/renditions`, Tauri `get_image_rendition` (raw bytes; `cancel_thumbnail` stops it).
  - Viewer: startup probe (`image-decode-support.ts`), screen-sized first, full size on first zoom.
    Probe samples checked in WKWebView (all three decode) and headless Chrome (AVIF only).
  - **HEIC:** full size needs a system decoder (macOS; Windows with the HEIF extensions). Elsewhere
    only a JPEG inside the file is shown, so an ordinary iPhone HEIC gives the viewer's error message.
  - Not tested: the running app by hand, Windows shell (its thumbnails stop at 4096 px), Linux.
- 2026-12-28 claude: independent review findings fixed.
  - Root checks on renditions/thumbnails were already in (`c5a1a20a`); now tested, symlink and `%2E%2E`
    escapes included (`tests/uri_roots_routes.rs`). Same gap closed for icons, Finder tags, Spotlight
    comments and `archive:` folders in the chat file list.
  - PSD/PSB over 100 MP is scaled down. A HEIF JPEG under a quarter of the picture's `ispe` edge (and
    under the size asked for) is no longer served as the picture.
  - Cache hits take no render permit; `PlatformAdapter::can_thumbnail` avoids copying a remote file
    nothing can draw (Linux: videos only).
  - Detached viewer probes decode support; "Copy image" copies the full picture as PNG.
  - Not tested: Linux code (not compiled here), Windows, clipboard write in a real web view.
