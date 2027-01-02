# 0576 F3 shows JSONL one record at a time, research records as messages

Status: open
Priority: high
Subsystem: frontend, backend
Depends on: 0574

## Context
Maintainer (2027-01-02): the JSONL preview does not work well, it just pages the content. Cause:
`structuredFormat()` in `frontend/src/features/preview/file-viewer-controller.ts` sends `.jsonl` to the
bounded **JSON** viewer, which pages by bytes, while `.ndjson` gets the line-based view. A test fixes
this choice ("opens .jsonl through the bounded highlighted JSON viewer"). The line-based view shows each
record as one raw cell, so it is not good enough either.

The backend already has most of what is needed: `NdjsonSource`
(`crates/fm-application/src/media/structured_view/json.rs`) indexes lines with sparse checkpoints and
reads rows by number without loading the file.

Decision: keep the `.jsonl` extension. Other tools, editors and the index already understand it; the
content (`format`, 0574) says which rendering fits.

## Acceptance Criteria
- `.jsonl` and `.ndjson` open in the same record view: a virtualized list of records beside the selected
  record. Up/Down, PageUp/PageDown, Home/End and "go to record" work from the keyboard.
- The list shows a title, type and date when recognised, otherwise the line number and a short excerpt.
- **Any JSONL**: the record as formatted, highlighted JSON.
- **Research records** (`format`, or the same keys as in the older export): a message with a clear title,
  channel, date, type, language and counts, a link to the source, and the body as Markdown. A toggle
  shows the JSON.
- Transcript segments show their time and link to that moment in the video.
- Comments show as blocks below their parent, paged.
  Selecting a comment offers its parent. Older records without `parentId` are matched by `url`.
- Search finds records by text and moves between matches. Filter by `type`, so comments can be hidden.
- An invalid, empty or very long line shows a clear message in its place and does not stop the view.
- Opening a 586 MB file shows the first records without waiting for the full scan, and memory stays bounded.
- Record content is untrusted: no scripts, no raw HTML and no remote images are loaded; only `http` and
  `https` links open, in the external browser.
- Browser and Tauri hosts behave the same; texts in all 8 locales.
- Tests: format selection, both renderings, legacy records, hostile Markdown and links, invalid lines,
  keyboard use, comments of a parent in another part of the file, virtualization.

## Implementation Notes
- Extend `StructuredSource` rather than adding a second viewer. Today `read_ndjson_rows` reads a line of
  any length and sends it whole: bound both the read and the response, with "load the full record" for a
  long one.
- List rows need a summary (title, type, date), not the whole record. Let the backend return it, so 200
  transcripts are not sent to draw a list.
- Comments can be anywhere in the file after weekly updates. Build the parent index during the
  background line scan, for research records only and with a limit; show when it is still being built.
- Reuse the viewer's Markdown rendering and safe-link handling.
- DTO changes: `pnpm api:export` and `pnpm api:generate`.

## Agent Notes
- 2027-01-02 claude: planned, not started.
