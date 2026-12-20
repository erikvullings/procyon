# 0518 Photo culling: ratings, flags, side-by-side compare, RAW+JPEG as one

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the photos review. Similar-shot grouping is 0170.
