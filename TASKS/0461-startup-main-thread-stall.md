# 0461 Do not block the main thread on the first semantic status read

Status: done
Priority: medium
Subsystem: desktop
Depends on: none

## Context
Every launch logged `main_thread_stall` of 8.5–8.9 s, and the first Settings > Semantic open sat on
`get_semantic_component_status` / `get_semantic_library_status` / `get_semantic_gemma_library_setup`
for 8–10 s. `setup()` in `apps/fm-desktop/src-tauri/src/lib.rs` ran
`block_on(service.semantic_library_status(Host))` before opening the first window. That resolves
the library, which calls `ManagedSemanticComponentCapability::status`, which verifies every installed
payload with `verified_installed_payload_memoized`. The memo is per process, so the first call of
each launch re-hashes the model, runtime and worker (several GB).

## Acceptance Criteria
- The first window is not delayed by payload verification.

## Implementation Notes
- The status call is spawned instead of awaited. The indexing task already spawned before it
  resolves the library the same way, so nothing depended on the ordering.

## Agent Notes
- Done; clippy clean. Not measured: the stall was inferred from the log (constant ~8.8 s, ends as
  setup ends) and the code path, not profiled. Check the next launch log for `main_thread_stall`.
- Not done: the first semantic calls after launch still wait ~9 s behind the same hashing (they
  serialise on the component mutex). Persisting the verification stamp across launches would remove
  it but weakens an integrity check, so it needs its own decision.
