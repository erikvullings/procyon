# 0569 Convert an image to a favicon set

Status: done
Priority: medium
Subsystem: backend, frontend, media
Depends on: none

## Context
Turn a selected SVG, PNG or JPEG into a website icon set, as favicon.io does (the user's sample `favicon_io.zip` sets the file names).

## Acceptance Criteria
- An image action writes into a `favicon/` folder with the usual conflict choice, never overwriting silently.
- `favicon.ico` (16, 32, 48), `favicon-16x16.png`, `favicon-32x32.png`, `apple-touch-icon.png` (180), `android-chrome-192x192.png`, `android-chrome-512x512.png`.
- `site.webmanifest`: `{"name":"","short_name":"","icons":[192 and 512 with src "/android-chrome-<size>.png", type image/png],"theme_color":"#ffffff","background_color":"#ffffff","display":"standalone"}`; name optional in the dialog.
- An SVG source is also copied as `favicon.svg`; an HTML `<link>` snippet is written or offered for copying.
- Non-square sources are padded with transparency, not cropped.
- Tests: sizes inside the `.ico`, padding, SVG input.

## Implementation Notes
- `image` already builds with the `ico` feature; `resvg` is a dependency of `fm-metadata`.
- Next to the image batch tools: `crates/fm-application/src/media/image_batch.rs`, `frontend/src/features/image-batch/` (task 0536). Check whether it accepts SVG input.

## Agent Notes
- 2027-01-01: Written from a design interview with the user; decisions above are agreed. Not started.
- 2027-01-01: Done. Action `client.favicon` -> dialog (`frontend/src/features/favicon/`) -> `create_favicon` (`crates/fm-application/src/media/favicon.rs`, `POST /api/v1/files/favicon`); drawing in `crates/fm-metadata/src/favicon.rs`. Output goes to `favicon/` beside the source; existing folder: Replace / Keep both. HTML is offered for copying, not written.
- SVG with `<text>` is refused (no fonts). Of a multi-selection only the first picture is used. A write failing midway (disk full, dropped SFTP) leaves a partial set.
- Not verified: dialog in the running app (jsdom test only), Windows.
