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

## Start here
- `crates/fm-semantic-worker/src/lib.rs`, `crates/fm-semantic-worker/src/semantic_storage.rs`,
  `crates/fm-semantic-worker/src/ingestion.rs`, `crates/fm-application/src/service.rs`,
  `crates/fm-knowledge/src/semantic_library.rs`, `crates/fm-knowledge/src/semantic_components.rs`.
- Architecture test: `crates/fm-test-support/src/architecture.rs`.

## Steps
One file per PR. Pure moves; no behaviour change.
1. For the file being split, list its top-level items and group them by responsibility. Write the
   grouping into Agent Notes first.
2. Create the new modules (e.g. `crates/fm-semantic-worker/src/dispatch.rs`, `state.rs`,
   `search.rs`, `themes.rs`, `photos.rs`, `knowledge.rs`); move items with `pub(crate)` visibility;
   keep public re-exports unchanged.
3. Move the matching tests into a sibling `*_tests.rs` (the crate already uses that pattern, e.g.
   `corpus_themes_tests.rs`).
4. Run the crate's tests after each move.
5. Add a test in `crates/fm-test-support/src/architecture.rs` that fails for any non-test `.rs` file
   over 1 500 lines unless listed in an allowlist constant; start the allowlist with the current
   offenders so the test passes, and remove each file from it once split.

## Verify
- `cargo nextest run -p <crate>` after each move; `cargo nextest run --workspace` at the end.
- `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the general architecture review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
