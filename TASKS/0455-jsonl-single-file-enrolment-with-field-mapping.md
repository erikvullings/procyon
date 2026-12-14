# 0455 Single-file JSONL enrolment with a chosen field mapping

Status: done
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: 0283

## Context
A JSONL export (e.g. 300k scraped YouTube transcripts: `title`, `text`, `summary`, `url`,
`channel.title`, many metadata keys) must be added to the semantic index **as a single file** from the
file context menu, not by enrolling its folder. Task 0283 already converts JSONL record-by-record and
guesses fields from alias tables (`title`/`text`/`channel`/`date`); a feed like this one needs the
user to say which keys are the title, body, source and reference, and which extra keys to keep.

## Acceptance Criteria
- A file context-menu action "Add to semantic index…" on a `.jsonl`/`.ndjson` file opens a dialog that
  samples the first records, lists the keys (dotted paths for nested objects, e.g. `channel.title`)
  with example values, suggests a mapping, and lets the user pick: title, body (one or more keys),
  source, reference (URL/id), date, and extra keys to include.
- Confirming enrols that one file (a file root; not its folder, siblings stay unindexed). The mapping
  is stored on the root, survives restart, and changing it re-indexes the file.
- The converter uses the mapping when present (no alias guessing); unmapped keys are never indexed.
  Without a mapping the 0283 behaviour is unchanged.
- Every record stays its own unit with line provenance; title, source/date and reference go to the
  unit's section path once per record, not into the body.
- API/DTOs regenerated via the pnpm scripts, mock/http/tauri parity, i18n in all 8 locales.
- Tests: converter mapping (dotted paths, extra keys, array body, missing keys), worker metadata
  validation, file-root enrolment and reconcile, fingerprint changes with the mapping, dialog model.

## Implementation Notes
- Converter `fm-semantic-conversion/src/formats/jsonl.rs`; metadata rides `DocumentMetadata`.
- `fm-semantic-library` cannot depend on the conversion crate (same layer): the root stores its own
  `JsonlRecordMapping`; the host sends it to the worker as JSON in the ingestion metadata map.
- Host windowing: `fm-knowledge/src/semantic_indexing.rs` (`ingest_jsonl_windows`, `ingest_and_wait`).

## Agent Notes
- 2026-12-13 claude: created; starting.
- 2026-12-13 claude: done. Converter `JsonlFieldMapping` (dotted paths, body list, extras, reference as
  3rd section-path element) + `jsonl_inspect.rs` sampler; `fm-semantic-library` root stores its own
  `JsonlRecordMapping` (+ policy validation); `semantic_library.rs` rejects a mapping on recursive
  roots; `semantic_indexing.rs` handles a file root (synthetic one-entry page) and hashes the mapping
  into the source fingerprint (mapping change => re-index); worker parses `jsonl_mapping` metadata.
  Inspect endpoint `POST /api/v1/semantic/library/jsonl/inspect` (+ Tauri command, mock). Frontend
  dialog `features/semantic/jsonl-index-dialog.ts`, action `client.indexJsonlFile` (only when themes
  are available). Limits: 4 MiB sample, keys alphabetical, file inside an enrolled recursive folder
  not special-cased. Not verified: a real worker/embedding run over the 585 MB file.
