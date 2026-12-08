# 0417 Semantic indexing policy and RAG cancellation move out of the Tauri adapter

Status: done
Priority: medium
Subsystem: backend
Depends on: none

## Context
`apps/fm-desktop/src-tauri/src/commands.rs` held real application logic: the managed-indexing
flow (reconcile after enrolling a folder or changing its workspaces, reindex after a model
install or migration, resume on startup, the reindex-pending marker) and the RAG operation
cancellation registry. The Axum host had none of it, so browser and desktop behaved differently
(spec rule 9) and none of the flow was testable without Tauri.

## Acceptance Criteria
- A `SemanticIndexingPolicy` (`Unmanaged` default, `Managed { reindex_pending_marker }`) lives in
  `fm-application` and is set once on the service; hosts do not carry indexing flags
- The follow-up indexing work runs inside the existing service methods
  (`confirm_semantic_enrolment`, `update_semantic_root_workspaces`, accept-offer,
  complete-migration) and `resume_semantic_indexing_on_startup`
- RAG preview/generate/cancel are service methods; the cancellation registry is in the service
- New REST route `POST /api/v1/semantic/library/roots/{rootId}/rescan` (`rescanSemanticRoot`,
  204) with a utoipa path; generated OpenAPI and Orval client regenerated
- Flow tests run in `fm-application` against fake capabilities, without Tauri
- Tauri commands for these flows are plain delegation; `AppState` loses `rag_cancellations`,
  `semantic_managed_components` and `semantic_reindex_pending_marker`

## Implementation Notes
- `semantic_host/semantic_indexing_policy.rs`: the policy enum, `model_changed_after_install`,
  `persist_reindex_pending`.
- `semantic_host/rag_operations.rs`: `RagOperations::{begin, cancel}` over
  `fm_knowledge::CancellationRegistry` (bounded pre-cancel tombstones, duplicate-id rejection).
- `service/semantic_indexing.rs`: `with_semantic_indexing_policy`, background reconcile
  (failures logged, never undo the durable consent change), reindex after model change with a
  10 s grace for the previous worker, startup resume (restore remembered model first, then
  resume an interrupted reindex or reconcile all roots).
- Rescan needs the same authority as enrolment; an unmanaged service accepts and does nothing.
- Tests: `crates/fm-application/tests/semantic_indexing_policy.rs` (10), unit tests in the two new
  modules, and `rescan_route_...` in `apps/fm-server/tests/semantic_library_routes.rs`.

## Agent Notes
- Behaviour change: the Axum server is still built with the `Unmanaged` policy, so it does not
  reconcile or reindex on its own. It now shares the code path, so enabling it is one builder
  call; deciding to do so (worker/model ownership on the server) is a separate decision.
- Rescan on the server therefore returns 204 and indexes nothing today; on desktop it reindexes.
- The RAG cancel operation is not exposed over REST (it never was); only the service method
  exists. Add a route if the browser host needs cancellation.
- Follow-up: frontend wiring for the rescan route (hand-written `frontend/src` was out of scope;
  only the generated client changed) and `FileManagerClient` parity for the three adapters.
- Not verified: Windows/macOS CI, the desktop app running end to end (no Tauri UI run), real
  worker/model reindex (fakes only).

### Follow-up (2026-12-08)
- `SemanticLibraryStatusDto.indexingManaged` says whether the host indexes on its own
  (`SemanticIndexingPolicy::is_managed`). `rescanSemanticRoot` is now a required
  `FileManagerClient` method in all three adapters (HTTP adapter added; the mock checks the
  root), and Settings offers "Rescan folder" only when `indexingManaged` is true, so the browser
  against an unmanaged server no longer gets a button that does nothing. The server route is
  unchanged (204, no-op when unmanaged).
