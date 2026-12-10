# 0450 Justified Photos view

Status: partial (cloud-placeholder icon waits for 0445)
Priority: low
Subsystem: frontend
Depends on: 0134

## Context
Arke and rustyfiles have a Photos view that lays pictures out in rows at their own aspect
ratios (justified layout), not square tiles. Procyon has a thumbnail grid (0134) and a gallery
lightbox.

## Acceptance Criteria
- A Photos view mode lays out images and videos in justified rows with a target row height
  (adjustable), using image dimensions from metadata where known and the thumbnail otherwise.
- Virtualised: 10,000 photos scroll smoothly; only visible rows request thumbnails.
- Keyboard navigation follows visual order; Space opens the gallery lightbox at that item.
- Non-media entries are hidden in this view, with a count and a toggle.
- Cloud placeholders show the cloud icon (0445), never a downloaded thumbnail.

## Implementation Status
Done (frontend only, no backend or generated-file change; works through every `FileManagerClient`
adapter because it reuses the thumbnail, summary and viewer paths):
- `directory-table/photos-layout.ts`: pure justified-row algorithm (`justifyRows`, `visibleRows`,
  `scrollTopToReveal`, `photosDisplayOrder`, `isPhotoEntry`), tested in `photos-layout.test.ts`.
- `DirectoryGrid` takes a `photos` attribute: rows at each picture's aspect ratio, row-height slider
  (80-400 px), virtualised by row (only visible rows render and request thumbnails; tested with
  10,000 entries). Sizes come from the picture summary when it has them and otherwise from the
  thumbnail's natural size once it loads; unknown sizes lay out as 3:2 and rows re-justify as sizes
  arrive.
- Non-media entries (folders, documents, audio, the parent row) are hidden, with a status count and
  a Show/Hide toggle; shown they sit in the rows as named square tiles.
- Tab state lives in the Meiosis tree (`photosViews` slice, `setPhotosViewPatch` /
  `deletePhotosViewPatch`), is cleaned up when a tab closes and re-keyed when it moves. It is
  session state, not persisted with the workspace (no `DirectoryViewMode` backend change).
- View menu entry "Photos (justified)" in all eight locales (`pane.photosView`, `photos.*`).
- Keyboard: Up/Down step through the pictures on screen (hidden entries skipped), the cursor row
  scrolls into view, Space opens the gallery lightbox at the cursor's picture.

Not done: the cloud-placeholder icon criterion (needs 0445, which is not implemented). Not tried:
the real desktop app or a browser against a large photo folder; visual polish (CSS) is unreviewed.
Up/Down move one picture, not one row; row-aware vertical navigation would need the layout in the
pane.
