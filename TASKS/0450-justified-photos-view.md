# 0450 Justified Photos view

Status: done except the cloud-placeholder icon, which is blocked on 0445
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
- The choice persists with the workspace: `DirectoryViewMode::Photos` plus `PhotosViewSettings`
  (`row_height` 80-400, clamped in the domain, and `show_others`) on the tab's view configuration,
  carried by the DTOs and the `updateView` patch, remembered per folder like the other view fields.
  Both use `#[serde(default)]`, so older workspaces and folder memories load unchanged. The OpenAPI
  document and Orval client were regenerated (`photosViewSettingsDto`). The store-only `photosViews`
  slice is gone; the pane reads the tab's persisted view. The slider previews while dragging and
  persists on release.
- View menu entry "Photos (justified)" in all eight locales (`pane.photosView`, `photos.*`).
- Keyboard: Up/Down move one visual row to the picture nearest horizontally (pure
  `photosRowMove`, fed by the rows the grid lays out), Page Up/Down a screen of rows, Left/Right one
  picture (wrapping into the neighbouring row), Home/End the first/last shown picture; hidden
  entries are skipped. The cursor row scrolls into view, Space opens the gallery lightbox.

Checked in the browser (mock runtime, Vite from this worktree): the menu entry, mode switch, the
toolbar, show/hide of other files, justified tiles and Down moving to the tile in the next row.
The mock folders hold no pictures, so real aspect ratios and thumbnails were not seen.

Not done: the cloud-placeholder icon criterion (needs 0445, which is not implemented). Not tried:
the real desktop app against a large photo folder.
