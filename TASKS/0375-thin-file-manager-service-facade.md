# 0375 Move logic and state out of the FileManagerService facade

Status: done
Priority: high
Subsystem: backend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. CLAUDE.md says `FileManagerService` public methods are thin delegation
calls, but `crates/fm-application/src/service.rs` (9,775 lines, 6.3k before the test block at
~6263) has 65 fields, 348 public fns, and real logic in the facade:
`generate_rag_answer_with_cancellation` (95 lines), `resolve_rag_request` (61),
`prepare_document_summary_images` (65), `generate_document_summary` / `preview_document_summary` /
`generate_ephemeral_document_summary` / `prepare_ephemeral_document_summary` /
`resolve_document_summary_request`, `resolve_corpus_theme_scope`, `export_corpus_themes`,
`restore_remembered_view` / `remember_tab_view`, `update_semantic_gemma_media` (73),
`update_settings` (71). It also owns state: `rag_ephemeral: Mutex<HashMap<Uuid, SavedRagConversation>>`,
`rag_conversation_path`, `semantic_vocabulary_path`.

## Acceptance Criteria
- No public facade method longer than ~25 lines except constructors
- RAG request resolution, ephemeral RAG conversations and their paths live in `RagCoordinator` (`rag.rs`)
- Document-summary request/image preparation lives in `DocumentSummaryCoordinator` (`document_summary.rs`)
- Corpus-theme scope resolution lives in `CorpusThemeCoordinator`; tab-view memory lives in the workspace service
- Semantic vocabulary path/state owned by the semantic vocabulary module
- Existing tests pass unchanged (move tests with the code)

## Implementation Notes
- Capability services must not depend on `FileManagerService` (CLAUDE.md); pass them the narrow deps they need.
- Consider splitting the remaining `impl FileManagerService` across `service/{files,semantic,knowledge,agent,…}.rs` once the logic is out.

## Agent Notes
- Created from the 2026-12-05 review.
- Done (branch `refactor/0375-thin-facade`, uncommitted): RAG resolution/answer/conversations + paths -> `RagCoordinator`;
  summary request/image prep -> `DocumentSummaryCoordinator` (`SummaryContext`); theme scope/export -> `CorpusThemeCoordinator`;
  vocabulary path + attach/review/delete -> `VocabularyCatalog`; Gemma media change -> `SemanticIndexingService`;
  tab-view memory -> `folder_views`; `update_settings` split (MCP checks in `McpManager`).
  fm-application: clippy clean, 1718 tests pass. service.rs 9,794 -> 8,885 lines.
- Done later: `impl FileManagerService` split across `service/*.rs` (22 topic modules; service.rs 9,794 -> ~4.3k incl. tests);
  tab-view memory now `WorkspaceService::apply_command_remembering_views` (`workspace/view_memory.rs`).
- Left: six public methods are 26-30 lines (mostly signature lines); service.rs tests were not split per module.
