# 0536 Image batch tools: resize, convert, rotate, strip metadata

Status: open
Priority: medium
Subsystem: backend, frontend, media
Depends on: none

## Context
Procyon edits image metadata losslessly (0274) and annotates photos, but simple batch jobs still need
another app: shrink 40 photos for an email, convert HEIC to JPEG for a website, rotate a scan, or
remove GPS and camera data before sharing. File managers such as XnView, Total Commander plugins and
macOS Quick Actions offer these.

## Acceptance Criteria
- An "Images" action group on a selection of images, each a cancellable operation with progress,
  writing new files (suffix or target folder, never overwriting without the usual conflict choice):
  - **Resize**: longest side / width / height / percentage, "only shrink", quality setting.
  - **Convert**: JPEG, PNG, WebP, AVIF, TIFF, HEIC (where an encoder is available); colour profile
    converted to sRGB or kept.
  - **Rotate/flip**: lossless for JPEG (DCT transforms) where possible, otherwise re-encode with a
    note; or just set the EXIF orientation.
  - **Strip metadata**: remove all, or keep a chosen subset (e.g. keep copyright, drop GPS and
    camera serial), losslessly through the 0274 containers.
- Presets ("Email: 1600 px, JPEG 80, no GPS") saved and available from the command palette and
  recipes (0167).
- Works on any provider (streams in and out); runs in parallel within a CPU budget.
- Tests per action, including lossless JPEG rotation byte-equality of the image data and GPS removal
  verified by re-reading.

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
