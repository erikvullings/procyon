# 0378 Extract the knowledge, semantic and RAG cluster into fm-knowledge

Status: done
Priority: medium
Subsystem: backend, semantic
Depends on: 0375, 0377

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. ~35–40k lines in fm-application form one subsystem: `knowledge_*`
(9 modules incl. `knowledge_service.rs` 3k, `knowledge_dsl.rs` 2.3k, `knowledge_search.rs` 1.8k),
`semantic_*` (~15 modules incl. `semantic_library.rs` 4.7k, `semantic_components.rs` 4.1k,
`semantic_indexing.rs` 2k), `rag.rs`, `rag_query_planning.rs`, `corpus_themes.rs`,
`corpus_theme_export.rs`, `document_summary.rs`. It slows incremental builds of the whole app
and has no enforced boundary.

## Acceptance Criteria
- New crate (e.g. `crates/fm-knowledge`) owning those modules behind narrow traits for VFS reads and LLM calls
- fm-application keeps only composition and DTO mapping for this area
- `workspace_architecture` test extended to assert the new crate's allowed dependencies
- Measurable: incremental `cargo check -p fm-application` after touching a non-knowledge file is faster (record before/after in Agent Notes)

## Implementation Notes
- Do 0375 first so RAG/summary logic is out of the facade, and 0377 so LLM calls go through fm-llm.
- Feature flags `zvec` / `gemma-native` must move or forward correctly.
- May be split further into subtasks per cluster if the move is too large for one PR.

## Agent Notes
- Created from the 2026-12-05 review.
- Dependency map (checked with a script over `crate::` references): ~30k of the ~45k lines have no dependency on `ApplicationError`,
  `Rejection`, `LlmProfileService` or `FileManagerService`; those moved first. The rest needs a seam:
  `rag`, `document_summary`, `knowledge_answer`, `knowledge_mapping`, `knowledge_service`, `corpus_themes`, `corpus_theme_export`,
  `semantic_vocabulary` use `ApplicationError`/`Rejection`; `rag`, `document_summary`, `knowledge_answer` also take `&LlmProfileService`;
  `document_conversion` uses `file_editor`; `knowledge_service` touches `service`.
- Slice 1 done: new `crates/fm-knowledge` (layer 4; `fm-application` is now layer 5, hosts 6) owns `semantic`, `semantic_components`,
  `semantic_hardening`, `semantic_indexing`, `semantic_ingestion`, `semantic_library`, `semantic_model_change`, `semantic_ocr`,
  `semantic_residency`, `knowledge`, `knowledge_dsl`, `knowledge_release`, plus the `evaluation`-gated `semantic_evaluation` and
  `semantic_production_evaluation` (task 0379). `fm-application` re-exports them under the old paths, so hosts and tests are unchanged.
  `semantic_component_mapping`/`semantic_library_mapping` stay in fm-application: they are `impl FileManagerService` DTO glue.
- `workspace_architecture`: layers updated, plus `fm_knowledge_depends_only_on_the_semantic_and_contract_crates`.
- Measured: `cargo check -p fm-application --lib` after appending a comment to `service/files.rs` (warm cache, same machine):
  before 18.4 / 15.0 / 34.1 / 37.4 / 17.9 / 13.5 s (median ~18 s, noisy); after 8.5 / 9.3 / 8.1 s.
- Slice 2 done. Error seam: `KnowledgeError` (fm-knowledge) maps to `ApplicationError` by `From`; `Rejection` and the `reason` codes
  moved with it, and `RejectionExt::into_platform` stays in fm-application. LLM seam: `LlmProfileError`, `EndpointLocality` and
  `LlmTestErrorCategory` moved into `fm-llm`; `fm_knowledge::llm_gateway::KnowledgeLlm` (profile lookup, summary context window,
  vision support, generate) is implemented by `LlmProfileService`, so no knowledge code sees profiles, consent or host policy.
  VFS reads need no new trait: the crate already depends on `fm-vfs`, which is the provider trait.
- Moved: `rag`, `rag_query_planning`, `document_summary`, `document_conversion`, `knowledge_answer`, `knowledge_search`,
  `knowledge_mapping`, `knowledge_service`, `knowledge_evaluation` (evaluation-gated), `corpus_themes`, `corpus_theme_export`,
  `semantic_vocabulary`, `knowledge_evidence_cache`, `rejection`. `fm-knowledge` is ~41k lines, `fm-application` ~56k.
  `FileManagerService` facade tests moved to `fm-application/src/knowledge_service_tests.rs`; moved tests use a `TransportLlm` double
  (`fm-knowledge/src/test_llm.rs`) over the existing transport fakes instead of the real profile service.
- Features: `zvec` now lives on fm-knowledge and fm-application forwards it (`cargo tree --features zvec` resolves `zvec-rust`);
  `gemma-native` still forwards to `fm-semantic-worker` directly, which is where it takes effect.
- `workspace_architecture` allows `fm-llm` for fm-knowledge (request and error types only).
- Measured after slice 2 (same method as above): 7.3 / 7.4 / 7.3 s, down from ~18 s before the extraction.
- Caveats: the moved modules carry file-level `allow(missing_docs)` (records moved verbatim); items became `pub` rather than
  `pub(crate)` because fm-application consumes them across the crate boundary.
