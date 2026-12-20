# 0502 Viewer renditions for images the web view cannot show

Status: open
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
