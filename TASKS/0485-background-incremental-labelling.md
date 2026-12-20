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

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review (gaps listed in 0460's notes).
