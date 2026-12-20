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

## Agent Notes
- 2026-12-20 claude: drafted from the viewer review.
