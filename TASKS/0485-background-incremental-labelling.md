# 0485 Label in the background, incrementally, with progress

Status: done
Priority: medium
Subsystem: backend, semantic, frontend
Depends on: 0460

## Context
0460 labels only when "By vocabulary" opens, as one long request with a spinner. Any document
change relabels the whole scope; labelling a subset scope replaces the vocabulary's whole
generation; the "already labelled" memo lives in memory and is lost on a worker restart. On a
large feed the first open takes minutes with no feedback, and appending a day of new messages
relabels everything.

## Acceptance Criteria
- Attaching a vocabulary to a root or workspace, and finishing an index run, schedule labelling as
  a background job (operation centre entry) with progress (chunks done / total), pause and cancel.
- New or changed chunks are labelled incrementally against the stored concept thresholds; a full
  pass (new background statistics) runs only when the concept revision changes or the corpus grew
  by more than a set share since the last full pass.
- Subset scopes add to the generation instead of replacing it.
- The labelling memo (request digest, documents revision) is persisted with the generation.
- The view opens immediately with the last published generation and a "labels updating" notice.
- Tests: appending 100 records labels 100 records; a worker restart does not relabel an unchanged
  index; cancel keeps the previous generation.

## Start here
- `crates/fm-semantic-worker/src/vocabulary_labelling.rs` (`label_vocabulary`).
- `crates/fm-semantic-worker/src/semantic_storage.rs` (`next_concept_generation`,
  `publish_concept_annotations`).
- Operation centre / jobs: how indexing jobs report progress in `crates/fm-knowledge/src/`.
- Read 0460's Agent Notes for the current memo and trigger behaviour.

## Steps
1. Persist the labelling memo (request digest, documents revision, per-concept thresholds) with the
   published generation.
2. Trigger a background labelling job when a vocabulary is attached to a root/workspace and when an
   index run finishes for an attached scope. Show it in the operation centre with progress (chunks
   done/total), pause and cancel.
3. Incremental mode: label only chunks added or changed since the memo's documents revision, using
   the stored thresholds; append to the generation.
4. Full pass only when the concept revision changes or the corpus grew > 25 % since the last full
   pass (setting).
5. Subset scopes add to the generation instead of replacing it.
6. The view opens with the last published generation and shows "labels updating" while a job runs.

## Verify
- Tests: append 100 records → 100 labelled; restart worker → no relabel; cancel keeps previous
  generation; concept edit → full pass.
- `cargo nextest run -p fm-semantic-worker labelling`; `pnpm --dir frontend exec vitest run
  src/features/semantic`; `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review (gaps listed in 0460's notes).
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-30 claude: done. Worker (catalog schema 15, `semantic_storage/labelling_memo.rs`): memo,
  matches by chunk content hash (chunk ids change on re-ingest) and labelled scopes. A full pass
  (new or changed concepts/config, or > 25 % new texts) covers every scope labelled before. The
  memo is dropped before publish, so an interrupted run is followed by a full pass. Host:
  `fm-knowledge/src/labelling.rs` (one job per vocabulary, newest queued request per scope),
  triggers in `fm-application/src/service/labelling.rs` (attach, completed index run) and the view
  (`backgroundLabelling`; other callers such as export and stance still label synchronously).
  Index-run trigger runs only where `label_after_indexing` is spawned (desktop with managed
  components). Gaps: no pause (one worker request per pass; cancel only); the 25 % share is a
  constant, not a setting; hashes of removed documents stay until the next full pass; not tried
  with a real model or on Windows.
