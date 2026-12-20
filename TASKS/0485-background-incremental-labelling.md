# 0485 Label in the background, incrementally, with progress

Status: open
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
