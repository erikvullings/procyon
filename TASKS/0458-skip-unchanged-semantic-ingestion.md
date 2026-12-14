# 0458 Skip unchanged documents on the semantic startup scan

Status: done
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: 0455

## Context
Every launch re-ingested every enrolled file (about 2 s per document): the worker converted,
chunked, embedded (cache hits), staged a new generation and published it, even when nothing had
changed. The Operations Centre also called the scan "Semantic indexing".

## Acceptance Criteria
- A document whose source and processing are unchanged is not converted, embedded or
  republished; no new generation is staged.
- Anything that shapes the output invalidates the skip: content, title, source/root/workspace,
  modification time, media type, PDF image consent/budget, JSON Lines window position/count/key
  mapping, converter and chunker version, model identity and preprocessing.
- Only complete (source-complete) generations are skipped, so partial/OCR/coverage-note documents
  are retried as before.
- Activity label reads "Updating semantic index".

## Implementation Notes
- Worker catalog schema 9: `generations.ingest_signature`. `IngestionCoordinator::ingest` computes
  `ingest_signature` after hashing, asks `generation_with_signature`, and otherwise records the
  signature after publish. Media (image/audio/video) ingestion is not skipped.
- The host still reads and hashes each file and records the observation; only the worker work is
  skipped. A host-side size/mtime skip would save that read too (not done).
- Documents published before this change have no signature: they are ingested once more, then skip.

## Agent Notes
- 2026-12-14 claude: done. Test `unchanged_document_is_not_ingested_again`. Not timed on the real
  library.
