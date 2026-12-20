# 0489 Typed protobuf messages and streamed responses for theme IPC

Status: open
Priority: medium
Subsystem: semantic, backend
Depends on: none

## Context
Theme analysis, vocabulary themes and labelling travel as JSON inside a protobuf envelope
(`corpus_theme_ipc.rs`, `ThemeRequest::Concepts`, `ThemeRequest::LabelConcepts`, "no proto change"
in 0456/0460). The 1 MiB message budget is handled by *thinning* responses
(`encode_response_bounded`, map points dropped first) and by refusing large requests (512 concepts,
~900 KB). This hides schema drift from `fm-semantic-protocol`'s versioning, silently truncates
results, and blocks 0478 (more vectors per concept) and 0481 (larger aggregations).

## Acceptance Criteria
- Theme and labelling requests/responses become versioned protobuf messages in
  `fm-semantic-protocol`; JSON payloads remain readable for one release for old workers.
- Large results stream as several messages (header, pages, end) instead of being thinned; the host
  assembles them with the same bounds it applies today, and any truncation is reported to the UI.
- Long requests report progress messages on the same stream (labelling, 0485).
- The worker signature/release preflight is updated (`pnpm run release:preflight`).
- Tests: a 5 000-point map arrives whole; an old JSON request still works; progress messages
  arrive in order.

## Start here
- `crates/fm-semantic-worker/src/corpus_theme_ipc.rs` (`ThemeRequest`, `encode_response_bounded`).
- `crates/fm-semantic-protocol/proto/semantic/v1/worker.proto` (message definitions; generated code
  is never hand-edited).
- Host client side: search `ThemeRequest` in `crates/fm-knowledge/src/`.
- Release preflight: `pnpm run release:preflight` (worker closure change rules in `CLAUDE.md`).

## Steps
1. Define proto messages `ThemeAnalyzeRequest/Response`, `ConceptThemesRequest/Response`,
   `LabelConceptsRequest/Response` mirroring the current JSON structs field by field.
2. Add a streamed response shape: `ThemeResponseHeader`, `ThemeResponsePage`, `ThemeResponseEnd`
   (with `truncated: bool`), and `ThemeProgress { done, total }`.
3. Worker: accept both the old JSON envelope and the new messages for one release; respond in the
   format of the request.
4. Host: send new messages; assemble pages with the same bounds as today; surface `truncated` to the
   UI.
5. Remove `encode_response_bounded` thinning for the new path.

## Verify
- Tests: a 5 000-point map arrives whole; an old JSON request still works; progress arrives in order.
- `cargo nextest run -p fm-semantic-worker`; `cargo nextest run -p fm-semantic-protocol`;
  `pnpm run release:preflight --no-gh`; `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the general architecture review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
