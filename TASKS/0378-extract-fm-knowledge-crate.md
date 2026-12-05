# 0378 Extract the knowledge, semantic and RAG cluster into fm-knowledge

Status: open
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
- Created from the 2026-12-05 review; not started.
