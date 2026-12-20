# 0537 PDF tools: merge, split, reorder, rotate, images to PDF

Status: open
Priority: medium
Subsystem: backend, frontend, viewers
Depends on: none

## Context
PDFs are the most common document format people manage, and the most common small jobs on them —
merge two scans, take out page 3, rotate a sideways page, turn phone photos of receipts into one
PDF — send people to online services that upload their documents. Procyon already views PDFs and
converts PPTX to PDF.

## Acceptance Criteria
- Actions on selected PDFs (and images), each producing new files through the operation engine:
  - **Merge** in selection order (reorderable in the dialog), keeping bookmarks per source where
    possible.
  - **Split**: every page, every N pages, or by ranges (`1-3, 5, 8-`), named from a template.
  - **Extract / delete pages** by range.
  - **Rotate pages** (all or ranges) by 90/180/270.
  - **Images to PDF**: one page per image, page size fit/A4/Letter, EXIF orientation honoured.
- A page-thumbnail strip in the PDF viewer to select pages, drag to reorder, rotate and delete, then
  "Save as…".
- Encrypted PDFs ask for the password; output never silently drops encryption (asks).
- Pure Rust (`lopdf` or similar) for structure edits; no rasterisation of vector pages.
- Tests: merge preserves page count and text; split ranges; rotate sets `/Rotate`; images to PDF
  page count and orientation.

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
