# 0487 Split the largest backend modules

Status: done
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
- 2026-12-23 engine.rs pre-move inventory (Status stays open): baseline before any move was
  `export PATH="$HOME/.cargo/bin:$PATH"; cargo nextest run -p fm-search` = 74 passed, 1 skipped.
  The 4,231-line file's top-level items group by responsibility as follows: lines 1–45 are the
  module documentation and shared imports; lines 47–51 are the batch size/interval constants;
  lines 53–156 are the public `SearchError`, `UnevaluatedPredicate`, `ProviderSearchLimitation`,
  `SearchStart`, and `SearchOptions` types; lines 158–455 are the `SearchEngine` struct and its
  public constructor/materialized/start/cancel/limitations impl; lines 457–603 are `SearchContext`,
  `SearchExecutionTracker` and its impl, `execution_mode`, `can_accelerate`, and
  `CompletionCoordinator` and its impl; lines 605–756 are `run_search_indexed`; lines 758–856 are
  `indexed_entry_summary` and `visible_indexed_paths`; lines 858–931 are `native_walk_builder`,
  `native_walk`, `WALK_QUEUE`, and `parallel_walk`; lines 933–1258 are `run_search_native`; lines
  1260–1285 are flat-listing page/reachability helpers; lines 1287–1381 are the provider archive
  member limit and `scan_archive_through_provider`; lines 1383–1824 are the VFS scan limits,
  `run_search_vfs`, `VfsScanError`, and `scan_vfs_file`; lines 1825–1889 are `flush`; lines
  1891–2061 are `archive_member_summary`, `build_entry_summary`, `excluded_name`,
  `matches_summary`, `inferred_mime`, and platform `is_hidden`; lines 2063–4,231 are the inline
  test module and its fixtures/tests. Planned pure-move modules are `engine/types.rs` (public DTOs
  and the `SearchEngine` facade), `engine/context.rs`, `engine/indexed.rs`, `engine/native.rs`,
  `engine/flat.rs`, `engine/vfs.rs`, `engine/summary.rs`, and sibling `engine_tests_*.rs` test
  modules split at test boundaries. `engine.rs` will retain module declarations and the existing
  public re-exports; cross-module items will use `pub(crate)`.
- 2026-12-23 engine.rs split completed (Status stays open; do NOT start the other remaining
  file): pure moves only; the public DTOs and `SearchEngine` facade remain in `engine.rs`, while
  traversal/context/helpers moved into focused sibling modules and all inline tests moved to
  test-only modules. Actual line counts before → after: `engine.rs` 4,231 → 459;
  `engine/context.rs` 165, `engine/flat.rs` 138, `engine/indexed.rs` 277, `engine/native.rs` 427,
  `engine/summary.rs` 252, `engine/vfs.rs` 468. Test-only files: `engine/engine_tests.rs` 528,
  `engine/engine_tests_1.rs` 668, `engine/engine_tests_2.rs` 720, and
  `engine/engine_tests_3.rs` 264. Every new non-test file is below 1,500 lines. Cross-module
  items use `pub(crate)`; the existing crate-root public exports are unchanged. The file was
  removed from `OVERSIZED_FILE_ALLOWLIST`, and no source or fingerprint source list still names
  the old path. Verification: baseline and final `cargo nextest run -p fm-search` both = 74 passed,
  1 skipped; `cargo nextest run -p fm-test-support` = 13 passed, 0 skipped; `cargo clippy -p
  fm-search --all-targets -- -D warnings` passed; `cargo check -p fm-application` passed;
  `cargo fmt --all -- --check` and `git diff --check` passed. No full workspace suite was run for
  this single-file step. Remaining 0487 work is only
  `crates/fm-semantic-worker/src/knowledge_retrieval.rs`. Status remains open and all changes
  remain uncommitted.
- 2026-12-23 handover (Status stays open; do NOT start the next file in this
  run): split and verified so far — `fm-semantic-worker/src/lib.rs`
  (7,370 → 148), `semantic_storage.rs` (4,545 → types 476, catalog 545,
  summaries 462, catalog_ops 276, annotations 277, generations 305,
  reader 336, helpers 627, `semantic_storage_tests.rs` 1,236) and
  `ingestion.rs` (4,841 → planning 418, backend 265, coordinator 1,215,
  helpers 180, `ingestion_tests_1.rs` 1,857, `ingestion_tests_2.rs`
  1,436; test helpers are duplicated in both test modules, with
  `#[allow(dead_code)]` on the copies only one chunk uses, and
  `parse_jsonl_window`/`EMBEDDING_CHECKPOINT_INPUTS` re-exported only
  under `#[cfg(test)]`). Both are removed from `OVERSIZED_FILE_ALLOWLIST`.
  Verification: `cargo nextest run -p fm-semantic-worker` = 255 passed,
  1 skipped (baseline-identical); `cargo clippy -p fm-semantic-worker
  --all-targets -D warnings` clean; `cargo nextest run -p fm-test-support`
  = 13 passed (guard predicate broadened from `*_tests.rs` to any
  `_tests` name so `ingestion_tests_1.rs` is recognised; allowlist
  sorted/unique assertion added). Remaining, in order: (1)
  `crates/fm-application/src/service.rs` (4,309 — facade only, tests
  715–4,309 to `service_tests_*.rs`; baseline fm-application 1,990 passed
  / 10 skipped), (2) `crates/fm-knowledge/src/semantic_library.rs`
  (4,984; baseline fm-knowledge 311 passed), (3)
  `crates/fm-knowledge/src/semantic_components.rs` (4,129),
  (4) `crates/fm-search/src/engine.rs` (4,231; baseline fm-search 74
  passed / 1 skipped), (5) `crates/fm-semantic-worker/src/knowledge_retrieval.rs`
  (3,400 — in fm-semantic-worker, not fm-knowledge). Planned groupings
  for these five are recorded in the 2026-12-22 continuation note below.
  Next agent: start with service.rs; re-record its baseline first, split
  one file at a time, run the owning crate's tests after each, remove
  each from the allowlist, then finish with workspace nextest + lint
  before marking done.
- 2026-12-22 continuation: the previous pass marked this done after only
  `fm-semantic-worker/src/lib.rs`; the remaining seven files are now split
  one at a time, pure moves, with crate tests after each. Baselines before
  any move: fm-semantic-worker 255 passed / 1 skipped; fm-application
  1,990 passed / 10 skipped; fm-knowledge 311 passed; fm-search 74 passed /
  1 skipped. Grouping planned per file (pre-split line ranges):
  - `semantic_storage.rs` (4,545): `types.rs` (DTOs/manifest, 17–490),
    `catalog.rs` (`SemanticCatalog` impl, 492–2,343), `reader.rs`
    (`CatalogReader`, 2,345–2,680), `helpers.rs` (`StorageError`, schema,
    inserts/loads, validation, vector codec, 2,681–3,304), tests →
    `semantic_storage_tests.rs`.
  - `ingestion.rs` (4,841): `planning.rs` (stage/document/window types,
    traits, 23–465), `backend.rs` (`PipelineIngestionBackend`, 466–703),
    `coordinator.rs` (`IngestionCoordinator` impl, 704–1,907), `helpers.rs`
    (receipt/error, signals, hashing, ids, 1,908–2,084), tests split at
    `#[test]` boundaries into `ingestion_tests_*.rs`.
  - `service.rs` (4,309): the non-test part is already only the facade
    (1–714: capability submodules, `FileManagerService` struct, one
    `impl` block, helpers); the file is 3,595 lines of inline tests.
    Move tests to `service_tests_*.rs`; no non-test split needed.
  - `semantic_library.rs` (4,984): `types.rs` (24–1,022), `service.rs`
    (`SemanticLibraryService` impl, 1,023–2,876 — split at a method
    boundary if still > 1,500), `feed.rs` (feed/scope types, 2,877–3,030),
    `tenant_tests.rs` (3,032–3,380), `managed.rs` (3,381–3,548),
    `locked.rs` (3,549–3,841), `projections.rs` (3,842–4,984).
  - `semantic_components.rs` (4,129): `types.rs` (15–1,357), `capability.rs`
    (trait + unavailable impl, 1,358–1,602), `fake.rs` (1,603–2,434),
    `managed.rs` (2,476–3,416), `helpers.rs` (3,417–4,077), tests
    (4,079–4,129).
  - `engine.rs` (4,231): `types.rs` (48–479), `context.rs` (480–605),
    `indexed.rs` (606–933), `native.rs` (934–1,260), `flat.rs`
    (1,261–1,393), `vfs.rs` (1,394–1,831), `summary.rs` (1,832–2,063),
    tests split at `#[test]` boundaries.
  - `knowledge_retrieval.rs` (3,400): `types.rs` (32–510), `service.rs`
    (511–941), `fusion.rs` (942–1,303), tests split at `#[test]`
    boundaries.
- 2026-12-22 split of `crates/fm-semantic-worker/src/lib.rs` only (one file per PR;
  the other files stay on the architecture line-limit allowlist for follow-up cuts,
  as TASKS/README.md Track B already anticipates). Baseline before the move:
  `cargo nextest run -p fm-semantic-worker` = 255 passed, 1 skipped.
  Grouping of the 7,370-line `lib.rs` by responsibility (line ranges pre-split):
  - `endpoint.rs` (95–471): `PipeSecurityError`, `Endpoint`, `LaunchSecret`,
    `WorkerConfig`, `ServerError`, `ClientError` — IPC endpoint/config/errors.
  - `connector.rs` (472–1462): `ConnectorSource`, developer/managed resolvers,
    `ManagedModel`, `ManagedWorkerLaunch`, `WorkerConnector` — process launching.
    Its tests move to `connector_tests.rs` (1,464–1,822).
  - `client_types.rs` (1,823–2,219): `LocalIo`, `ClientInner`, pending-request
    bookkeeping, `WorkerClient` struct, host DTOs, ingestion/query/knowledge
    backend traits.
  - `client.rs` (2,220–3,485): `impl WorkerClient`, `TextEmbeddingBackend`,
    deadline/cancellation/remote-error helpers — the multiplexed IPC client.
  - `server.rs` (3,486–4,147): `RuntimeState`, `Document`, `Job`, connection
    state, `WorkerServer` constructors/`run`, `serve_connection`,
    `run_text_embeddings`, `run_photo_vectors`.
  - `dispatch.rs` (4,148–5,543): `handle_frame` request dispatch.
  - `server_helpers.rs` (5,544–6,029): connection cancellation, pending-ingestion
    discard, frame sending.
  - `server_scans.rs` (6,030–6,441): bounded query/event scans.
  - `server_util.rs` (6,442–6,894 plus 7,321–7,370): protocol-error helpers,
    session/secret checks, launch identity, runtime-directory/secret files,
    `run_local` (Unix/Windows), Windows pipe-security helpers.
  - `tests.rs` (6,896–7,319): crate-root tests (launch identity, config).
  `lib.rs` keeps only the doc header, module declarations, the shared imports,
  and `pub use`/`pub(crate) use` re-exports; public API unchanged.
- 2026-12-22 split done (pure moves, `pub(crate)` visibility for cross-module
  items, public `pub use` re-exports unchanged). Line counts before → after:
  `lib.rs` 7,370 → 148; new `endpoint.rs` 378, `connector.rs` 995,
  `connector_tests.rs` 358, `client_types.rs` 398, `client.rs` 1,270,
  `server.rs` 666, `dispatch.rs` 1,397, `server_helpers.rs` 490,
  `server_scans.rs` 417, `server_util.rs` 511, `tests.rs` 420 — all under the
  1,500-line limit. Added the guard to `fm-test-support`: `MAX_SOURCE_LINES`,
  `OVERSIZED_FILE_ALLOWLIST` (54 pre-existing offenders, `fm-semantic-worker/src/lib.rs`
  already removed), `is_test_file`/`oversized_non_test_files`, a unit test, and
  the `non_test_source_files_stay_under_the_line_limit` workspace test (fails on
  new offenders and on stale allowlist entries). The other files named in
  Context (`ingestion.rs`, `semantic_storage.rs`, `service.rs`,
  `semantic_library.rs`, `semantic_components.rs`, `engine.rs`,
  `knowledge_retrieval.rs`) are intentionally untouched, as one file per PR;
  they remain on the allowlist for follow-up cuts.
  Verification: baseline `cargo nextest run -p fm-semantic-worker` 255 passed,
  1 skipped; after the split 255 passed, 1 skipped (identical). `cargo clippy
  -p fm-semantic-worker --all-targets -D warnings` clean; `cargo check -p
  fm-knowledge -p fm-application` clean. `cargo nextest run --workspace
  --no-fail-fast`: 5,823 passed, 34 skipped. First workspace run had two
  `fm-platform-macos` clipboard failures under parallel load; both pass in
  isolation (shared-pasteboard flake, unrelated — no platform files touched).
  `pnpm run lint` clean (fmt + clippy workspace + Biome).
- 2026-12-19 claude: drafted from the general architecture review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-23 service.rs continuation (Status stays open): baseline
  `export PATH="$HOME/.cargo/bin:$PATH"; cargo nextest run -p fm-application` was recorded before
  any move, but compilation stopped in pre-existing uncommitted 0487 work because
  `fm-knowledge/src/semantic_production_evaluation.rs` still includes the deleted
  `fm-semantic-worker/src/ingestion.rs` and `semantic_storage.rs` paths. No files outside this
  step's scope were changed to work around that baseline failure. Top-level grouping in the
  4,309-line `service.rs`: lines 3–32 declare the existing per-capability `service/` modules;
  lines 34–169 are shared imports; lines 171–189 are URI/extension helpers; lines 191–293 are the
  `FileManagerService` struct; lines 295–304 are `credential_storage_dto`; lines 306–610 are the
  remaining facade constructors/platform/event-bus impl; lines 612–622 are
  `From<WorkspaceSummary> for WorkspaceSummaryDto`; lines 624–712 are transfer, LLM, uninstall and
  chat helper functions; lines 714–4,309 are inline tests. The non-test facade is already below
  1,500 lines, so the pure move is the test module into sibling `service_tests_*.rs` files:
  general/plugin/operation/semantic/settings tests, file/media/structured/editor/search/disk-usage
  tests, and platform/action/trash/workspace tests, with shared test support kept in a test-only
  module as needed. Existing capability delegations remain in `service/`; no public API or behaviour
  change is intended.
- 2026-12-23 service.rs move completed (Status stays open; the other four 0487 files remain):
  moved all 97 inline tests without changing the facade or public exports. `service.rs` is 4,309 →
  721 lines. New test-only files are `service/service_tests.rs` (573 lines, shared fixtures),
  `service_tests_1.rs` (769 lines, 27 general/plugin/operation/semantic/settings/workspace tests),
  `service_tests_2.rs` (1,285 lines, 34 file/media/structured/editor/search/disk-usage tests), and
  `service_tests_3.rs` (973 lines, 36 platform/action/trash tests). All are below 1,500 lines;
  cross-module test fixtures use `pub(crate)`, and `service.rs` was removed from
  `OVERSIZED_FILE_ALLOWLIST`. Current-tree verification: baseline and post-split
  `cargo nextest run -p fm-application` both exit 101 before compiling `fm-application`, because
  pre-existing `fm-knowledge/src/semantic_production_evaluation.rs` includes the deleted
  `fm-semantic-worker/src/ingestion.rs` and `semantic_storage.rs`; post-split
  `cargo clippy -p fm-application --all-targets -- -D warnings` exits 101 for the same reason.
  `cargo check -p fm-application --lib --no-default-features` passes; `cargo nextest run -p
  fm-test-support` = 13 passed, 0 skipped; `cargo fmt --check` passes. Isolated HEAD-worktree
  verification of only these service files is recorded in the next note.
- 2026-12-23 isolated service.rs verification: in a detached HEAD worktree with only `service.rs`
  and the four new `service_tests*.rs` files copied (byte-identical to this tree), `cargo nextest
  run -p fm-application` = 1,990 passed (1 slow), 10 skipped, and `cargo clippy -p fm-application
  --all-targets -- -D warnings` passed. The current tree's default `cargo check -p fm-application
  --lib` also passes. The current-tree test/clippy blocker remains the pre-existing stale
  `fm-knowledge` include paths described above; no unrelated files were changed to bypass it.
  Remaining 0487 files: `fm-knowledge/src/semantic_library.rs`, `fm-knowledge/src/semantic_components.rs`,
  `fm-search/src/engine.rs`, and `fm-semantic-worker/src/knowledge_retrieval.rs`. Status remains
  open and all changes remain uncommitted.
- 2026-12-23 semantic_library.rs pre-move grouping (Status stays open): baseline before any move
  was `export PATH="$HOME/.cargo/bin:$PATH"; cargo nextest run -p fm-knowledge` = 311 passed,
  0 skipped. Top-level items in the 4,984-line file are grouped by responsibility as follows:
  lines 1–1,022 are shared imports, public authority/capability/folder/estimate/status/configuration/
  access/cleanup/observer DTOs and traits, and private state (`LibraryData`, `PendingEnrolment`,
  `PendingExclusion`, `LibraryCache`, `ServerAccess`, `ManagedSemanticLibrary`,
  `SemanticLibraryBackend`, `SemanticLibraryService`); lines 1,023–2,876 are the
  `SemanticLibraryService` impl, split at method boundaries into construction/capability/status/
  enrolment (1,023–1,615), exclusion/cleanup/pause/root reconciliation (1,616–2,211), and
  indexing/feed/scope resolution/backend helpers (2,212–2,876); lines 2,877–3,030 are feed and
  resolved-scope DTOs plus tenant/location helpers; lines 3,031–3,380 are the five `tenant_tests`
  tests; lines 3,381–3,548 are managed-library construction, authorization and lock entry;
  lines 3,549–3,841 are `LockedLibrary` cache/transaction/cleanup logic; lines 3,842–4,301 are
  exclusion/projection/error-mapping helpers and `FeedDecisionScope`; lines 4,302–4,379 are the
  public error and parsing functions; lines 4,381–4,984 are composition, desktop attached-library
  and Gemma setup logic. The planned files are `types.rs`, `service.rs`, `operations.rs`, `scope.rs`,
  `feed.rs`, `managed.rs`, `locked.rs`, `projections.rs`, `error.rs`, `composition.rs`, and
  `tenant_tests.rs`, with the original file retaining only module declarations and exports.
- 2026-12-23 semantic_library.rs split completed (Status stays open): pure moves only; the
  existing public types, feed/scope DTOs, error and parsers remain in `semantic_library.rs` so
  their paths do not change. The service impl was divided at method boundaries into `service.rs`,
  `operations.rs` and `scope.rs`; managed/lock/projection/composition code and the five tenant
  tests moved to sibling modules. Cross-module helpers and methods use `pub(crate)`; composition
  public types/functions are re-exported from the original module. Actual line counts before →
  after: `semantic_library.rs` 4,984 → 1,313; `semantic_library/service.rs` 589,
  `operations.rs` 588, `scope.rs` 686, `managed.rs` 172, `locked.rs` 297, `projections.rs` 439,
  `composition.rs` 606, and `tenant_tests.rs` 346. Every non-test file is below 1,500 lines.
  `semantic_library.rs` was removed from `OVERSIZED_FILE_ALLOWLIST`; no code or fingerprint source
  list still names it, and the existing `semantic_production_evaluation.rs` fingerprint fix was
  left untouched. Final verification: baseline and post-split `cargo nextest run -p fm-knowledge`
  both = 311 passed, 0 skipped; `cargo nextest run -p fm-test-support` = 13 passed, 0 skipped;
  `cargo clippy -p fm-knowledge --all-targets -- -D warnings` passed; `cargo fmt --all -- --check`
  passed; `cargo check -p fm-application` passed; `git diff --check` passed. Remaining 0487 files
  are `fm-knowledge/src/semantic_components.rs`, `fm-search/src/engine.rs`, and
  `fm-semantic-worker/src/knowledge_retrieval.rs`. All changes remain uncommitted.
- 2026-12-23 semantic_components.rs pre-move inventory (Status stays open): baseline before any
  move was `export PATH="$HOME/.cargo/bin:$PATH"; cargo nextest run -p fm-knowledge` = 311 passed,
  0 skipped, using rustc 1.98.1. The 4,129-line file's top-level items group by responsibility as
  follows: lines 1–11 are shared imports and the `SemanticProfile` re-export; lines 13–1,354 are
  the public authority/operation/download/capability/lifecycle/disk-use/model/status/offer/consent/
  receipt/removal/migration/import DTOs and `SemanticComponentError` (including their inherent
  impls); lines 1,356–1,599 are `SemanticComponentCapability`, the unavailable capability, and the
  administrator-provisioned capability definition; lines 1,601–2,303 are the fake scenario/state/
  capability and its private fixture/validation helpers; lines 2,305–2,430 are the administrator
  capability's trait impl; lines 2,432–2,535 are index-removal host traits/error, managed
  configuration/adapters, pending state, and the managed capability struct; lines 2,537–3,415 are
  the managed capability impl; lines 3,417–3,917 are private blocking, lifecycle, DTO/error mapping,
  and state-error conversion helpers; lines 3,919–4,076 are the `SemanticComponentService` facade;
  lines 4,078–4,129 are two pause-guard helper tests. Planned pure-move modules are
  `semantic_components/types.rs`, `capability.rs` (including the administrator impl), `fake.rs`,
  `managed.rs`, `helpers.rs`, `service.rs`, and `semantic_components/helpers_tests.rs`; the original
  file will retain only module declarations and public re-exports. Every planned non-test file is
  below 1,500 lines.
- 2026-12-23 semantic_components.rs split completed (Status stays open): pure moves only. The DTO
  and error definitions remain in the original module so their paths and private-field visibility
  do not change; capabilities, fake/managed implementations, mapping helpers, the service facade,
  and the two helper tests moved to focused sibling modules. Public re-exports preserve the existing
  `semantic_components::*` API, and cross-module helpers use `pub(crate)`. Actual line counts before
  → after: `semantic_components.rs` 4,129 → 1,362; new `semantic_components/capability.rs` 377,
  `fake.rs` 712, `managed.rs` 995, `helpers.rs` 513, `service.rs` 163, and
  `helpers_tests.rs` 50. Every non-test file is below 1,500 lines. The file was removed from
  `OVERSIZED_FILE_ALLOWLIST`; no code or fingerprint source list still names the old path (only
  historical task documentation mentions it). Verification: baseline and final
  `cargo nextest run -p fm-knowledge` both = 311 passed, 0 skipped; `cargo nextest run -p
  fm-test-support` = 13 passed, 0 skipped; `cargo clippy -p fm-knowledge --all-targets -- -D warnings`
  passed; `cargo check -p fm-application` passed; `cargo fmt --all -- --check` and `git diff --check`
  passed; `pnpm run lint` passed (workspace rustfmt/clippy and Biome, 1,130 files checked). Remaining
  0487 files are `fm-search/src/engine.rs` and `fm-semantic-worker/src/knowledge_retrieval.rs`.
  Status remains open and all changes remain uncommitted.
- 2026-12-23 knowledge_retrieval.rs pre-move inventory (Status stays open): baseline before any
  move was `export PATH="$HOME/.cargo/bin:$PATH"; cargo nextest run -p fm-semantic-worker` =
  255 passed, 1 skipped. The 3,400-line file's top-level items group by responsibility as
  follows: lines 1–30 are module documentation and shared imports; lines 32–54 are the public
  and private retrieval limits; lines 56–508 are `FullTextCandidateIndex`, the public route,
  query, capability, policy, restriction, request/scope, ranked/fused candidate, evidence,
  trace, retrieval output, and error types with their inherent impls; lines 510–939 are
  `KnowledgeRetrievalService` and its implementation (construction/capabilities/retrieve,
  route execution, semantic/full-text candidate queries, materialization and authorization);
  lines 941–1,028 are `RoutePlan` and `ChunkIdentity`; lines 1,030–1,086 are
  `fuse_ranked_candidates`; lines 1,088–1,190 are candidate filling, scope ownership, failure
  mapping, and request validation; lines 1,192–1,301 are evidence construction and trace
  projection; lines 1,303–3,400 are the inline test module and its fixtures/tests. Planned
  pure-move modules are `knowledge_retrieval/mod.rs` (module declarations and unchanged public
  re-exports), `types.rs` (DTOs/constants/trait/error), `service.rs` (service and route /
  materialization implementation), `fusion.rs` (fusion, candidate, evidence and trace helpers),
  with tests split at test boundaries into sibling `knowledge_retrieval_tests*.rs` files.
  Cross-module items will use `pub(crate)`; no public API or behaviour change is intended.
- 2026-12-23 knowledge_retrieval.rs split completed (Status done): pure moves; the original file
  is now the `knowledge_retrieval/` directory module. Public re-exports are unchanged and
  cross-module items use `pub(crate)`. Actual line counts before → after: `knowledge_retrieval.rs`
  3,400 → `knowledge_retrieval/mod.rs` 41; `types.rs` 488; `service.rs` 541; `fusion.rs` 295.
  Test-only files are `knowledge_retrieval_tests.rs` 631 (shared fixtures), `knowledge_retrieval_tests_1.rs`
  484, `knowledge_retrieval_tests_2.rs` 410, and `knowledge_retrieval_tests_3.rs` 601. Every new
  non-test file is below 1,500 lines. Removed the file from `OVERSIZED_FILE_ALLOWLIST`. Updated
  `fm-knowledge/src/knowledge_evaluation.rs`'s `release_candidate_fingerprint` to include
  `worker/knowledge_retrieval/mod.rs`, `types.rs`, `service.rs`, and `fusion.rs`; no code references
  to the old path remain (only historical documentation). Mechanical comparison confirmed all
  implementation bodies and all 40 test bodies are unchanged, and all 27 original public items are
  re-exported. Verification: baseline and final `cargo nextest run -p fm-semantic-worker` =
  255 passed, 1 skipped; `cargo nextest run -p fm-knowledge` = 311 passed, 0 skipped;
  `cargo nextest run -p fm-test-support` = 13 passed, 0 skipped; `cargo clippy -p
  fm-semantic-worker --all-targets -- -D warnings` passed; `cargo check -p fm-application` passed;
  `cargo fmt --all -- --check` and `git diff --check` passed; `cargo nextest run --workspace
  --no-fail-fast` = 5,823 passed, 34 skipped (2 slow; non-fatal linker `__eh_frame` warnings);
  `pnpm run lint` passed (workspace rustfmt/clippy and Biome, 1,130 files). Additional
  `cargo nextest run -p fm-semantic-worker --features zvec knowledge_retrieval` = 40 passed,
  253 skipped, including the native hybrid test. All 0487 splits are complete; all changes remain
  uncommitted.
- 2026-12-23 independent review fixes (Status remains done pending final verification): restored the
  crate-visible `run_desktop_worker_with_factory` re-export required by `semantic-runtime` builds and
  the `#[allow(clippy::large_enum_variant)]` attribute on `ConnectorSource`. Tightened the line-limit
  test-file classifier to exact `tests.rs`, `*_tests.rs`, and `*_tests_N.rs` patterns (with negative
  cases for helper names), added a fixed reviewed `OVERSIZED_FILE_BASELINE` subset assertion so the
  allowlist cannot grow, and made directory traversal errors fail loudly. Focused verification:
  `cargo nextest run -p fm-test-support` = 13 passed; `cargo check -p fm-semantic-worker --features
  semantic-runtime --lib`, `--all-features --lib`, and `cargo check -p fm-application --all-features`
  all passed. Final verification: the previously failing unrelated `sendril-llm` retry test passed in
  isolation and in the following full run; `cargo nextest run --workspace --no-fail-fast` = 5,823
  passed, 34 skipped; `pnpm run lint` passed (workspace rustfmt/clippy and Biome, 1,130 files). All
  changes remain uncommitted pending the final review.
