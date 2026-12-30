# 0484 Case file and reproducible export of findings

Status: done
Priority: medium
Subsystem: frontend, backend, semantic
Depends on: 0477, 0480

## Context
An investigation ends in a report that others must be able to check. Today there is no place to
collect the messages found, no per-concept document export (0456 notes "no CSV export of
per-concept documents yet"), and nothing records which vocabulary revision, model and thresholds
produced a count. Without that, results cannot be reproduced or defended.

## Acceptance Criteria
- A **case**: a named collection the person adds records or passages to from any semantic view
  (shortcut `p` for pin), with a note per item and tags. Cases persist per workspace.
- Export a case, a concept's messages or any analysis panel as CSV, JSONL and a readable HTML/PDF
  report. Each row carries provenance: source file, line, byte offset, reference URL, date, source,
  concept URI and label, confidence, stance and rationale (0479), analyst decision (0480).
- Every export has a header/manifest: Procyon version, index revision, embedding model and
  version, vocabulary id + revision digest, labelling config, verifier model and prompt digest,
  filters, export time, and a SHA-256 of the source file.
- "Re-run this analysis" from a manifest reproduces the same counts on an unchanged index, or
  says what changed.
- An append-only activity log per case (who added, reviewed, exported what and when).
- Tests: export of a pinned record carries line and byte offset; manifest digests match; a changed
  vocabulary is detected on re-run.

## Start here
- Depends on 0477 (facets) and 0480 (decisions).
- Views to add "pin": `frontend/src/features/semantic/vocabulary-themes-view.ts`, `themes-view.ts`,
  `knowledge-evidence-list.ts`.
- Workspace-scoped storage: follow how saved searches are stored (task 0162).

## Steps
1. Model: `Case { id, name, created_at, items: Vec<CaseItem>, log: Vec<CaseLogEntry> }`;
   `CaseItem { record_ref, chunk_ref: Option, note, tags, added_at }`. Store per workspace in the
   backend (new `cases` module in `crates/fm-application/src/`), with DTOs and routes for both hosts.
2. "Pin to case" (key `p`) on every passage and record row; a Cases panel lists cases and items.
3. Export formats: CSV, JSONL, HTML report (PDF via the existing print path). Columns: source file,
   line, byte offset, reference URL, date, source, concept URI, label, confidence, stance, rationale,
   analyst decision, note.
4. Manifest (first rows of CSV as `#` comments; a `manifest` object in JSONL; a section in HTML):
   Procyon version, index revision, embedding model + version, vocabulary id + revision digest,
   labelling config, verifier model + prompt digest, filters, export time, SHA-256 of each source file.
5. "Re-run from manifest": compares current revisions with the manifest and either reproduces the
   counts or lists what changed.
6. Append-only log per case (added, removed, reviewed, exported, with time).

## Verify
- Tests: pinned record exports with line and byte offset; manifest digests match recomputed ones;
  changed vocabulary detected on re-run.
- `cargo nextest run -p fm-application cases`; `pnpm api:check`;
  `pnpm --dir frontend exec vitest run src/features/semantic`; `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-30 claude: done, with gaps. Store, renderers and manifest comparison in
  `fm-knowledge/src/cases/` (not `fm-application`, next to verdicts and themes); composition in
  `fm-application/src/service/cases.rs`; a client names only source + chunk, the passage itself is
  read server-side (`fm-semantic-worker/src/pinned_chunk.rs`); UI `cases.ts`, `case-panel.ts`,
  Pin button and `p`. Gaps:
  - only a case exports with provenance: no direct export of a concept's messages or of an analysis
    panel with a manifest (pin first; panel CSV from 0481 has no header).
  - PDF is printing the HTML report.
  - no pin in the evidence list; cluster view pins, but the case panel sits in the vocabulary view.
  - no case delete; no "reviewed" log action.
  - the file digest is taken at pin time, so an edit between indexing and pinning goes unnoticed;
    pinning and exporting read whole source files.
  - attached desktop hosts cannot change or export cases (shared file has one writer).
  - not tried with a real library, in the desktop app (download) or on Windows.
