# 0518 Photo culling: ratings, flags, side-by-side compare, RAW+JPEG as one

Status: done
Priority: medium
Subsystem: frontend, backend, photos
Depends on: none

## Context
Photos are well served for viewing and annotation: justified photos view (0450), lightbox with
slideshow, metadata editor (0274), captions, faces, XMP import and write-back (0425–0428), sidecars
that follow their photo (0432). Ratings show in tile captions (`image-caption.ts`), but culling a
shoot — the first thing photographers do after copying a card — is missing:
- no keyboard rating (0–5) or pick/reject flag while browsing or in the lightbox;
- no colour labels;
- no filter by rating, flag or label;
- no compare of two to four similar shots side by side with synchronised zoom and pan;
- RAW+JPEG pairs (`IMG_0001.CR3` + `IMG_0001.JPG`) show as two tiles.

## Acceptance Criteria
- Keys `0`–`5` set the rating, `P`/`X`/`U` pick/reject/unflag, `6`–`9` colour labels, in the photos
  view, grid and lightbox; auto-advance option.
- Values are written to XMP (`xmp:Rating`, `xmp:Label`, reject as rating −1 as Lightroom does)
  through the existing write-back path: into a sidecar for RAW, embedded for JPEG/HEIC where
  allowed, with undo.
- Quick filters: rating ≥ n, picks, rejects, label; "move rejects to trash" as one reviewed operation.
- Compare view: 2–4 selected photos side by side, synchronised zoom/pan, keyboard to promote one
  and reject the others.
- RAW+JPEG (same base name, same folder) shown as one tile with a badge; actions apply to both
  (companions already move together).
- Tests: rating write-back to a sidecar and to JPEG; filter state; pair grouping.

## Start here
- Photos view: `frontend/src/features/directory-table/photos-layout.ts`, lightbox files in
  `frontend/src/features/preview/`, captions `frontend/src/features/directory-table/image-caption.ts`.
- XMP write-back: `frontend/src/features/photos/photo-write-back-controller.ts` and its backend.
- Companions (RAW + sidecar): `grep -rn "companion" crates/fm-application/src/operations`.

## Steps
1. Keys in photos view, grid and lightbox: `0`–`5` rating, `P` pick, `X` reject, `U` unflag, `6`–`9`
   colour labels (red, yellow, green, blue). Setting "advance after rating".
2. Write values with the existing write-back path: `xmp:Rating` (reject = −1), `xmp:Label`
   (Red/Yellow/Green/Blue); RAW → sidecar `.xmp`, JPEG/HEIC → embedded. Undo through the operation
   history.
3. Quick filters in the photos toolbar: rating ≥ n, picks, rejects, label; "Move rejects to trash"
   opens the normal confirmation and runs as one trash operation.
4. Compare view: select 2–4 photos, press `C`; side by side, synchronised zoom/pan; `1`–`4` promotes
   one (pick) and rejects the rest after confirmation.
5. RAW+JPEG pairing: same base name, same folder, extensions in a RAW list + JPEG/HEIC → one tile with
   a "RAW+JPEG" badge; selection and actions apply to both.

## Verify
- Tests: rating write-back to sidecar and to JPEG; filters; pairing logic.
- `pnpm --dir frontend exec vitest run src/features/photos src/features/directory-table
  src/features/preview`; `cargo nextest run -p fm-application photos`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the photos review. Similar-shot grouping is 0170.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-28 claude: implemented. `cullPhotos` operation (`fm-application/src/photos/culling*.rs`,
  `fm-metadata/src/xmp_culling.rs`), `POST /api/v1/photos/culling/read`, frontend in
  `frontend/src/features/culling/` + `app/culling-wiring.ts`.
  - Embedded writes are JPEG only; RAW, HEIC and other formats get a sidecar (no HEIC writer).
  - Reject is `xmp:Rating` -1 and replaces the stars (undo restores them); pick is `xmpDM:pick` /
    `xmpDM:good`. Not checked against a real Lightroom.
  - On a photo under the cursor 0–9, P, X, U beat typeahead. The slideshow key moved from P to S.
  - Fixed on the way: C, the slideshow keys and Shift+=/- never reached the lightbox (blocked by the
    modal-dialog guard).
  - Each keypress is one operation in the operation centre, undone one at a time.
  - Checked in the mock runtime in a browser; not in the Tauri app, against a real backend, or on
    Windows/Linux.
- 2026-12-28 claude: review fixes. RAW partners are added only to what is chosen in a pane (keys,
  menu, toolbar, drag), no longer in the operations controller. `photo.xmp` is used only for a RAW,
  its developed partner, or the only picture/video of that name (so it stays consistent with XMP
  import for a lone photo). Limits: rename (F2 and multi-rename) acts on the shown file only: two
  renames would not be atomic and the shared sidecar follows neither half reliably. Import
  (`photos/scan.rs`) still reads `photo.xmp` for every photo of that name. Photos hidden later by
  an undo or an outside change are not pruned from the selection.
