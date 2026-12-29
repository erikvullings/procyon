# 0536 Image batch tools: resize, convert, rotate, strip metadata

Status: done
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

## Start here
- Lossless metadata: `crates/fm-metadata/src/image_edit.rs` (task 0274) and
  `crates/fm-application/src/media/image_metadata_edit.rs`.
- Actions registry and dialogs: `frontend/src/features/actions/`, `frontend/src/features/dialogs/`.
- Operation engine for new files: `crates/fm-application/src/operations/`.

## Steps
One PR per action, strip metadata first (smallest).
1. Strip metadata: options "all" or a keep-list (copyright, artist, date taken, orientation); writes a
   new file (or replaces after confirmation) using 0274's containers; GPS removal verified by reading
   back. Operation with progress.
2. Resize: modes long side / width / height / percent; "only shrink"; filter Lanczos3 (`image` crate
   or `fast_image_resize`; record the choice); output quality setting; keeps metadata except
   thumbnails.
3. Convert: targets JPEG, PNG, WebP, AVIF (only if an encoder is in the build), TIFF; HEIC only on
   macOS through the platform encoder; colour converted to sRGB unless "keep profile".
4. Rotate/flip: JPEG lossless via DCT-domain transform when dimensions are multiples of the MCU size;
   otherwise ask whether to re-encode or only set EXIF orientation.
5. Presets: name + action options; stored in settings; listed in the command palette and usable as
   0167 recipe steps.
6. All actions stream from/to any provider and run in parallel up to the CPU count.

## Verify
- Tests per action; lossless rotation keeps the image data bytes identical modulo the transform
  (compare decoded pixels after inverse rotation); GPS gone after strip.
- `cargo nextest run -p fm-application images`, `-p fm-metadata`; `pnpm api:check`;
  `pnpm --dir frontend exec vitest run src/features/actions`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-27 claude: implemented. Core `crates/fm-metadata/src/image_batch.rs` (`transform_image`);
  operation `transformImages` (`crates/fm-application/src/media/image_batch.rs`, shared output
  writer `media/new_output.rs`, also used by geo conversion); presets in settings `imagePresets`;
  dialog `frontend/src/features/image-batch/`, action plus one palette action per preset.
  Decisions: results are always new files; pixels unchanged → lossless metadata rewrite, rotation by
  EXIF orientation; otherwise Lanczos3 re-encode keeping the ICC profile; EXIF goes through the
  encoder with our own scrubber (little_exif corrupted lossless WebP).
  Not done: AVIF/HEIC output, conversion to sRGB, DCT-domain rotation, parallel items within a CPU
  budget (one at a time), recipe steps (needs 0167). TIFF output cannot carry EXIF (reported).
- 2026-12-28 (Claude, wave 5 review): fixed: notes for dropped frames/pages (animated WebP/PNG, multi-page TIFF) and for XMP/IPTC lost when a JPEG is converted.
- 2026-12-29 claude: closed the open items.
  - AVIF output (`ravif`, pure Rust, no `asm`, so no nasm; `media/image_codecs.rs`). Always sRGB
    (no ICC support in the encoder); XMP/IPTC not carried (reported).
  - HEIC in and out on macOS only, through `/usr/bin/sips` (no `unsafe`); hidden elsewhere
    (`RuntimeCapabilities.heicImages`). HEIC has no lossless rewrite: any change recompresses;
    depth/gain maps and XMP are lost (reported).
  - Colour: converting goes to sRGB unless "Keep" (`fm-metadata/src/color.rs`); 16-bit stays 16-bit.
  - Lossless JPEG rotate/flip: own coefficient transform (`fm-metadata/src/jpeg_lossless/`), baseline
    and progressive in, sequential out; same rule as `jpegtran -perfect` (only mirrored sides need
    whole MCUs). Checked once by hand against `jpegtran`: 149 transforms pixel-identical, 54 refusals
    matching. Arithmetic/12-bit files count as not lossless.
  - "Ask" is a choice in the dialog made before the run (re-encode or orientation tag), not a prompt
    per file; affected files are named in the report.
  - Parallel: the next items are computed ahead (`media/transform_ahead.rs`): CPU slots shared by
    the process (cores - 1, at most 8), 1.5 GiB per operation, an oversize picture runs alone.
    Reads, writes and conflicts stay one at a time; pictures are held in memory, up to 256 MiB each.
  - Recipe steps already existed (0167); they now take HEIC on macOS.
  - Added the missing target choice: write into the other pane's folder.
  - Fixed: `image` drops a TIFF's ICC profile once limits are set, so renditions and images-to-PDF
    showed wide-gamut TIFFs wrong.
  - Not verified: real camera HEIC files, Windows/Linux CI, the dialog in a running app, AVIF
    speed. Debug builds encode AVIF slowly (dependencies are unoptimised).
  - `fm-metadata` is in the semantic worker closure, so the desktop gate needs a new Gemma
    candidate (started by the push to `main`). `ravif`/`rav1e` are not in the worker.

- 2026-12-29 claude: review fixes. Removing metadata or location also cleans WebP/TIFF XMP
  (`fm-metadata/src/location_scrub.rs`) and cuts what follows a JPEG (MPF pictures, motion video;
  noted as `extrasRemoved`); this also applies to the metadata editor. HEIC converts to PNG.
  Cancelling kills `sips`. The old EXIF thumbnail's bytes are blanked.
