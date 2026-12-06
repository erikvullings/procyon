# 0311 Gallery lightbox

Status: done
Priority: low
Subsystem: frontend
Depends on: 0134

## Context
Thumbnails + grid (0134) and media streaming/preview (0087/0260) exist, but there's no
full-screen "photo-app" flip-through: open a selection of images/videos and page through them with
arrow keys, zoom, and minimal chrome. Great for curation and a big usability win for media libraries.

## Acceptance Criteria
- Enter a lightbox from a multi-selection or grid view: full-screen overlay, current item centred,
  left/right arrow (and J/K, swipe) to page, Esc to close returning focus/scroll to where you were.
- Supports images (zoom in/out + pan, fit/actual) and the existing video/audio players (0260/0262)
  inline; lazy-loads neighbours one step ahead.
- Thumbnail strip or count indicator ("3 / 12"); navigation respects the current sort/filter.
- Works in both hosts; keyboard-accessible (0066) with visible focus and aria roles.

## Implementation Notes
- Build on the grid's virtualized tile rendering (0134) and the F3 viewer (0087) for the actual
  decode/playback — the lightbox is a navigation shell over existing viewers, not a new renderer.
- Keep it a distinct route/tab state so it survives pane/tab memory (0270) and can open from either
  pane.

## Agent Notes
- 2026-11-08 claude: Built the navigation shell inside the existing F3 viewer (no new renderer):
  `features/preview/gallery.ts` (media filter + neighbours in pane order), `previewWiring.galleryOf/
  stepGallery` (listing = the sibling tab the viewer tab borrowed its folder from, sorted + quick-
  filtered like the pane via `visibleEntries`), key route `viewer-gallery` (J/K for every media kind;
  ArrowLeft/Right only for a fitted image, zoomed images keep panning), header "‹ 3 of 12 ›" with
  disabled ends (i18n x8). Tests: gallery.test.ts (3), keydown routes (3), viewer header (2).
- 2026-12-05 claude: Swipe paging: `swipeDelta` (gallery.ts, tested) + touch handlers on the fitted
  image body in file-viewer.ts (zoomed images keep touch for panning).
- 2026-12-05 claude: Remaining criteria. Lightbox = the viewer section gets `.fm-file-viewer-lightbox`
  (fixed full-window, black, role=dialog) whenever a gallery is in play; Esc (`viewer-gallery-close`
  route) closes it and `closeViewer` moves the source tab's cursor to the last viewed item (selection
  of 2+ kept), so the pane scrolls back to it. Multi-selection: `galleryPosition(..., selectedIds)`
  limits paging to 2+ selected media incl. the viewed one (selection read live from the source tab,
  so it survives tab switches; no extra state). Neighbour preload: `image-preloader.ts` (bounded,
  abortable cache, prev+next warmed on every ready state; controller `takePreloadedImage`).
  Thumbnail strip: `galleryWindow` ±8 around current, thumbnails from the grid's ThumbnailLoader
  ('small'), click jumps (`openGalleryEntry`); i18n `galleryStrip` x8. Tests: gallery.test.ts,
  controller preload, viewer lightbox/strip, Esc route.
  **Not verified visually or in a real host/touch device.** Video/audio are not preloaded (streamed
  by URL). Overlay covers the tab bar while open (Esc/close returns).
- 2026-12-05 claude: Verified in the browser host (fm-server + vite) on a real Downloads folder: F3 ->
  lightbox, J/K, strip, Esc + cursor return. Fixes from that: the global key handler's modal
  blocker swallowed Esc/J/K inside the role=dialog lightbox (now exempt for those keys); folder lookup
  prefers the tab that lists the file (F3 opens the viewer in the other pane); no `focusPane` on close
  (it raced the close command and left the other pane empty). Audio is no longer part of the gallery
  (video + images only); arrows page video too; strip uses 'medium' thumbnails ('small' is capped at
  3 KB files) with full-name fallback labels. Shift+F3/Cmd+Y (core.quickLook) had no keyboard route;
  added `core.quick-look`. Unverified: Tauri/macOS Quick Look panel.
- 2026-12-05 claude: Decision: F3 stays the plain viewer in the other pane; Shift+F3 is the new
  `core.lightbox` action (function bar's Shift layer shows "Lightbox"; Quick Look keeps Cmd+Y).
  The gallery/strip/Esc/J/K only apply to viewers opened as lightbox (`viewerByTab[].lightbox`);
  Shift+F3 on an open plain viewer of the same file converts it in place. On macOS the function-key
  Ctrl layer (Ctrl+F3 = sort by name, bar included) now answers to physical Ctrl as well as Cmd.
  Not verified in Tauri.
- 2026-12-06 erik: verified on Tauri; marked done.
