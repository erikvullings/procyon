# 0487 Split the largest backend modules

Status: open
Priority: medium
Subsystem: backend, semantic, architecture
Depends on: 0288

## Context
A handful of files carry a large share of the backend and of the merge conflicts:
`fm-semantic-worker/src/lib.rs` (7.4k lines, 44 modules declared plus 80+ top-level items),
`fm-knowledge/src/semantic_library.rs` (5.0k), `fm-semantic-worker/src/ingestion.rs` (4.8k),
`semantic_storage.rs` (4.5k), `fm-application/src/service.rs` (4.2k),
`fm-knowledge/src/semantic_components.rs` (4.1k), `fm-search/src/engine.rs` (3.5k),
`knowledge_retrieval.rs` (3.4k). Agents working on them read thousands of lines for a small change,
and unrelated tasks touch the same file. 0288 (incremental architecture deepening) is the umbrella;
this task names concrete cuts.

## Acceptance Criteria
- `fm-semantic-worker/src/lib.rs` keeps only module declarations, re-exports and the IPC entry;
  request dispatch, state and each capability (search, themes, photos, knowledge, documents) live
  in their own modules.
- `semantic_storage.rs` split by aggregate (catalog, chunks/vectors, annotations/generations,
  facets from 0477), each with its own tests file.
- `ingestion.rs` split into planning (what changed), conversion feed (windows), embedding batches
  and publication.
- `service.rs` (FileManagerService) keeps the facade; delegations grouped per capability file as
  `photos/` already does.
- No public API change; all tests pass unchanged; a soft limit (e.g. 1 500 lines per non-test file)
  checked in `fm-test-support` with an allowlist that only shrinks.

## Agent Notes
- 2026-12-19 claude: drafted from the general architecture review.
