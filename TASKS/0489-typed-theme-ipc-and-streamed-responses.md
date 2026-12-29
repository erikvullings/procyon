# 0489 Typed protobuf messages and streamed responses for theme IPC

Status: done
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
- 2026-12-23 review fixes (Status remains open pending release preflight): added a distinct
  `ClientFrame.typed_corpus_themes` RPC path and kept legacy JSON on `CorpusThemes`; the worker sends
  header -> live progress -> pages -> end, and the client assembles incrementally with ordered,
  bounded progress validation. Typed failure pages are accepted as the terminal alternative to the
  request kind. Non-sampleable omissions are rejected; map-only omissions return explicit
  `responseTruncated`/`mapPointsTruncated` metadata through worker, host DTO and frontend notices,
  never by overloading sampled/source flags. Nested entries, scalar/base pages, and label/failure
  responses are not split or silently dropped; oversized entries are errors. Host progress-aware
  semantic/coordinator APIs forward labelling callbacks, while old JSON and non-progress callers
  retain compatibility. The existing unary HTTP/Tauri request remains spinner-only; operation-centre
  background-job progress is the separate 0485 scope, not a hidden UI change in this task.
- Regeneration and tests: `PATH="$HOME/.cargo/bin:$PATH" cargo check -p fm-semantic-protocol` runs
  the existing `build.rs` prost-build/vendored-protoc generation into `OUT_DIR`; no generated protobuf
  file was hand-edited. Final tests: `cargo nextest run -p fm-semantic-worker --no-fail-fast` =
  266 passed, 1 skipped; `cargo nextest run -p fm-semantic-protocol --no-fail-fast` = 17 passed;
  `cargo nextest run -p fm-knowledge --no-fail-fast` = 312 passed; application `semantic_indexing` =
  35 passed, 1 skipped; affected frontend tests = 271 passed. `pnpm run lint` passes (workspace
  rustfmt/clippy and Biome). `pnpm api:export` and `pnpm api:generate` completed; `pnpm api:check`
  regenerates successfully but exits 1 because the intended OpenAPI/Orval changes are uncommitted
  (`git diff --exit-code`), not because generation is stale.
- Preflight blocker (release-process gate, not an implementation blocker): `pnpm run release:preflight
  --no-gh` exits 1 because tag `v0.8.0-17` already exists, HEAD is not on `origin/main`, and the signed
  opt-in candidate `semantic-v0.7.17-auto.176` (source `37679852`) reports worker build inputs changed,
  including `Cargo.lock`, `Cargo.toml`, `fm-metadata`, and many existing worker files. Preflight compares
  committed revisions and cannot see these uncommitted task files; once committed, the new
  protocol/worker closure also requires requalification. The prescribed separate release step is
  `node scripts/resign-gemma-candidate.mjs`, followed by the normal main/CI release flow. It was not
  run because this task explicitly prohibits commits, pushes, tagging and requalification. Task status
  and the README checkbox therefore remain open; all changes are intentionally uncommitted.
- 2026-12-23 final concurrency review and verification (Status remains open for the release gate above):
  independent review approved the bounded 16-item progress channel/backpressure, cancellation and
  receiver cleanup on every failed send, safe backend cleanup, and ordered draining. Regression tests
  cover a blocked backend after progress-send failure and a slow writer with complete ordered progress.
  `cargo nextest run -p fm-semantic-worker --no-fail-fast` = 268 passed, 1 skipped;
  `cargo nextest run --workspace --no-fail-fast` = 5,838 passed, 34 skipped; `pnpm run lint` passed.
  Non-blocking suggestion recorded: direct writer-failure tests for drain/page/end paths could be added
  later; current tests cover progress budget failure and slow-writer ordering. The feature-branch commit
  is intentionally allowed with this release-preflight note open; no tag, push, or requalification.
  `pnpm api:check` should be rerun after committing the generated OpenAPI/Orval artifacts.
- 2026-12-29 claude: closed. Implementation is on `main` (763760ea, released in v0.8.0-18); the
  signed candidates from `semantic-v0.7.18-auto.239` on contain it, so the release gate noted above
  is cleared. Re-checked: `cargo nextest run -p fm-semantic-worker -p fm-semantic-protocol
  -p fm-knowledge -p fm-test-support` = 768 passed, 1 skipped (5 000-point maps, legacy JSON request,
  ordered progress); theme view tests = 41 passed. `release:preflight --no-gh` fails today for
  unrelated reasons (tag exists, unpushed HEAD, later `fm-metadata`/`Cargo.toml` changes need a new
  candidate). Not re-run: full lint, `api:check`, a live run against an older installed worker.
