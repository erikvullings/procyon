# 0450 Justified Photos view

Status: open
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
