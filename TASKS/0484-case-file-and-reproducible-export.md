# 0484 Case file and reproducible export of findings

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
