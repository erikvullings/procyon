# 0537 PDF tools: merge, split, reorder, rotate, images to PDF

Status: done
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
  - ***Compress PDF**: Either by reducing image size, or in other ways, similar to macos offers a PDF 'filter' to compress the size, e.g. to send it by email.
- A page-thumbnail strip in the PDF viewer to select pages, drag to reorder, rotate and delete, then
  "Save as…".
- Encrypted PDFs ask for the password; output never silently drops encryption (asks).
- Pure Rust (`lopdf` or similar) for structure edits; no rasterisation of vector pages.
- Tests: merge preserves page count and text; split ranges; rotate sets `/Rotate`; images to PDF
  page count and orientation.

## Start here
- PDF viewer: `frontend/src/features/preview/` (search `pdf`).
- Operation engine for new files: `crates/fm-application/src/operations/`.

## Steps
1. Add `lopdf` to a new module `crates/fm-application/src/files/pdf_tools.rs` with pure functions:
   `merge(inputs: &[Document]) -> Document` (renumber objects, append page trees, keep outlines per
   source under a top-level bookmark with the file name), `split(doc, ranges) -> Vec<Document>`,
   `extract(doc, ranges)`, `delete_pages(doc, ranges)`, `rotate(doc, ranges, degrees)` (add to
   `/Rotate`), `images_to_pdf(images, page_size)`.
2. Range parser: `"1-3, 5, 8-"` → page indices; errors for out-of-range pages. Unit-test.
3. Encrypted inputs: try empty password; else ask; output keeps the same encryption unless the person
   chooses "remove protection".
4. Operations: each action is a cancellable operation writing new files with a name template
   (`{name}-part{n}.pdf`).
5. Viewer page strip: thumbnails of pages (render with the existing PDF viewer canvas), multi-select,
   drag to reorder, rotate, delete; "Save as…" applies the edits with the functions above.

## Verify
- Tests: merge page count and extracted text; split ranges; rotate sets `/Rotate`; images-to-PDF page
  count and orientation.
- `cargo nextest run -p fm-application pdf_tools`; `pnpm api:check`; `pnpm --dir frontend exec vitest
  run src/features/preview`; `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the feature suggestions.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-27 claude: implemented. Pure functions in `crates/fm-metadata/src/pdf_tools.rs` (there, not
  fm-application: `lopdf` was already its dependency); operation `editPdf`
  (`crates/fm-application/src/media/pdf_edit.rs`); "PDF tools..." action and dialog in
  `frontend/src/features/pdf-tools/`. Merge keeps each source's bookmarks under a bookmark named after
  it; named destinations are not carried over. JPEGs go into PDFs byte for byte, orientation by the
  page matrix. Compress shrinks embedded pictures (screen/email/print); CMYK, masked and other filtered
  images are left; "cannot be made smaller" is reported. Protection is kept unless removed on request.
  One password applies to all sources.
  Not done: page-thumbnail strip in the PDF viewer (select, drag, rotate, delete, Save as).
- 2026-12-28 (Claude, wave 5 review): open: split names are fixed (`<name>-partN.pdf`), no user template.
- 2026-12-29 claude: closed the open items.
  - Page strip (`frontend/src/features/pdf-pages/`): header button in the PDF viewer; virtualised
    thumbnails drawn with pdf.js; click/Ctrl/Shift selection, pointer drag, rotate, delete, reset;
    keyboard: arrows, Alt+arrows move, R/Shift+R turn, Space, Ctrl+A, Delete (never reaches the file
    list). "Save as..." runs `editPdf` action `arrange` (new file beside the original, conflict asked).
    Not offered for converted presentations.
  - Protected PDFs: the viewer asks for the password; saving keeps the protection unless removal is
    ticked. The password stays in viewer memory.
  - Split names: `nameTemplate` (`{name}`, required `{n}`), default `{name}-part{n}`; validated in
    Rust. Fixed on the way: a one-off conflict answer applied to every later output of the same file.
  - Limits: "Save as..." only takes a name, not another folder. Edits live as long as the opened
    document (not kept after reopening, no unsaved-changes warning). Merge does not carry named
    destinations. The PDF tools dialog does not prompt: without a password a protected file is
    reported as needing one.
  - Checked: unit/component tests; mock runtime in a browser (strip, drag, turn, delete, Save as).
    Not checked by hand: Tauri desktop, HTTP runtime end to end, separate viewer window, a really
    protected PDF in the viewer (pdf.js mocked in tests).
- 2026-12-29 claude: review fixes. A protected merge keeps the protection source's file identifier
  (the key is derived from it). "Apply to all" writes the remaining split parts in one go
  (`OperationProgressReporter::applies_to_all`). Splitting several files needs `{name}`. "PDF
  tools" reopens and asks for the password when a run reports protected input.
