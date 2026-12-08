# 0416 Viewer-session kernel and structured-source readers

Status: done
Priority: medium
Subsystem: backend
Depends on: none

## Context
`media/{docx_preview,pptx_preview,structured_view,sqlite_view}.rs` each kept their own
`Arc<RwLock<HashMap<Uuid, Arc<Session>>>>`, the same `session(id)` lookup and `close()`;
`source_revision()` and `validate_revision()` were byte-identical in docx, pptx and
structured_view; docx had its own `CancellationGuard`. Caps differed (8, 8, 16, none) and were
enforced by a semaphore in docx/pptx and a pending counter in sqlite. `structured_view.rs`
(1.9k lines) also branched on `request.format` in four places.

## Acceptance Criteria
- One `ViewerSessions<S>` owns the session map, the cap, lookup, close-and-cancel and
  cancel-on-drop; one `SourceBinding` owns the revision fingerprint and the conflict check
- All four viewers use it; docx/pptx/sqlite keep their caps and rejection reason
  (`TOO_MANY_PREVIEWS`), structured view gets a cap of 16 like sqlite
- Per-format structured readers (delimited, JSON, NDJSON, spreadsheet) sit behind a
  `StructuredSource` trait; the format `match`es collapse; parsers are testable as functions
  over bytes

## Implementation Notes
- `media/viewer_session.rs`: `ViewerSessions`, `SessionSlot`, `SourceBinding`, `CancelGuard`,
  `source_revision`, `ViewerSession` (one method, `cancel`).
- Cap: a slot is reserved before an open does work and lives inside the session. At the cap the
  open is rejected; nothing is evicted (closing a viewer in use is worse than refusing).
  Rejection text is now uniform: "at most N <noun> may be open; close one first".
- Dropping the last clone of a viewer's registry cancels the sessions it still holds.

## Agent Notes
- Done. Part 1: kernel and migration of all four viewers (tests: cap, close-and-cancel, drop-cancel,
  slot reservation, `CancelGuard`; structured cap test). Part 2: `StructuredSource` (async trait:
  `open`, `index`, `read_rows`, `update`) with `DelimitedSource`, `NdjsonSource`, `JsonSource`,
  `SpreadsheetSource` in `structured_view/{delimited,json,spreadsheet}.rs`; `source_for` is the
  single `match` on the format (was four, plus ad hoc `== Excel` checks). The workbook fallback
  (over budget) is a `SpreadsheetSource` open that returns `ExternalFallback`.
- New tests open each format through the service (CSV rows past the sample, TSV default, NDJSON
  line count, JSON windows, update rejected for NDJSON); none existed before for open/read.
- Not moved: per-session mutable state (`delimiter`, `has_header`, `workbook`, `progress`) still
  lives in `Session`, so the sources read it from there. A fuller split would put that state in
  each source; deferred as it touches every indexer.
- Behaviour changes: structured view cap 16 (new); a `delimiter` on a non-delimited open is now
  ignored instead of echoed in the response; rejection text for the caps is uniform.
- Windows CI not run; the new tests derive paths from a temp dir.
