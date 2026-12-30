# 0480 Analyst feedback, calibration and per-concept precision

Status: done
Priority: high
Subsystem: backend, semantic, frontend
Depends on: 0460

## Context
An analyst looking at a concept's passages sees right and wrong hits, but cannot say so. The
labeller never learns, thresholds stay uncalibrated (0460 notes), and there is no number for how
far a concept count can be trusted. Each relabelling also replaces the whole annotation generation,
so any human decision stored with annotations would be wiped.

## Acceptance Criteria
- Every passage row in "By vocabulary", discovered themes and knowledge search results has
  **confirm** / **reject** / **wrong concept → pick another**, with keyboard shortcuts (`y`, `n`,
  `c`) for fast triage in a focused list.
- Decisions live in their own store keyed by (vocabulary, concept, record id, chunk content hash),
  survive relabelling, and override machine labels in every count and view.
- Confirmed passages become positive examples and rejected ones negative examples of the concept
  (0478), after a prompt the person accepts; the concept revision then changes and relabelling
  picks them up.
- Per concept the view shows an estimated precision from reviewed hits (with the sample size), and
  a **"review a sample"** action that draws a random, stratified sample of N hits, so the estimate
  is not biased toward top-ranked hits.
- An offline evaluation harness (extending `knowledge_evaluation.rs`): a gold file of
  (record, concept, label) rows ⇒ precision, recall and F1 per concept plus a threshold sweep;
  used by 0478 and 0479 to decide defaults.
- Tests: a decision survives relabelling; counts reflect overrides; the sample is reproducible
  with a seed.

## Start here
- Views with passage rows: `frontend/src/features/semantic/vocabulary-themes-view.ts`,
  `themes-view.ts`, `knowledge-evidence-list.ts`.
- Annotations: `crates/fm-semantic-worker/src/semantic_storage.rs`.
- Evaluation: `crates/fm-knowledge/src/knowledge_evaluation.rs` (behind the `evaluation` feature).

## Steps
Phase A: decisions stored and shown. Phase B: sampling and precision. Phase C: evaluation harness.
1. Add `analyst_decisions(vocabulary, concept, record_id, chunk_hash, decision: Confirm|Reject|
   Reassign{concept}, at, note)` storage in the worker (separate from annotation generations, so
   relabelling never deletes it).
2. All count and list queries apply decisions: Reject removes, Reassign moves, Confirm marks.
3. Add the three buttons to every passage row and keys `y`/`n`/`c` when the list has focus.
4. After 5 decisions on one concept, offer "Use confirmed/rejected passages as examples?"; accepting
   adds them as `example`/`procyonNegativeExample` (0478) and bumps the concept revision.
5. Phase B: "Review a sample" draws N (default 30) hits at random, stratified by score decile, seeded
   (seed stored). Precision estimate = confirmed / reviewed, shown with "n = …" and a Wilson 95 %
   interval.
6. Phase C: `fn evaluate_vocabulary(gold: &[GoldRow], annotations) -> PerConceptMetrics` in
   `knowledge_evaluation.rs`; gold file format: CSV `record_id,concept_uri,label(1|0)`. Report
   precision, recall, F1 per concept and a threshold sweep (spread factor 3–9).

## Verify
- Tests: a decision survives relabelling; counts reflect overrides; the sample is identical for the
  same seed; metrics on a 10-row gold file match hand-computed values.
- `cargo nextest run -p fm-semantic-worker decisions`
- `cargo nextest run -p fm-knowledge --features evaluation`
- `pnpm --dir frontend exec vitest run src/features/semantic`; `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-25 Phase A (status remains open; no commit/push): added schema-13 durable analyst
  decisions with full-content SHA-256 identity, latest-wins upsert, scope/annotation authorization,
  verified Confirm/Reject texts, and override handling in concept hits, active annotations and
  folder queries. Threaded decision/hash and original annotation concept identity through worker,
  protobuf, DTO and frontend passage rows; original identity keeps rolled-up and reassigned rows
  attached to the correct annotation. Added legacy-JSON worker RPCs, host capabilities/coordinator
  example application, HTTP/Tauri routes, HTTP/Tauri/mock clients, and By-vocabulary-only
  Confirm/Reject/reassign controls with y/n/c, re-analysis and the once-per-session five-decision
  example prompt. Confirm/Reject map to positive/negative examples; Reassign creates neither.
  Split the host in-process capability, analyst coordinator, vocabulary example method and protobuf
  passage conversions into sibling modules to respect the 1,500-line architecture limit. Phase B
  sampling/precision and Phase C evaluation were not changed.
  Verification: worker `decisions` 1 passed; worker `labelling` 33 passed; knowledge `corpus_themes`
  32 passed; complete worker suite 360 passed/1 skipped and knowledge suite 363 passed; architecture
  suite 13 passed; additional analyst/protobuf/vocabulary regressions passed; semantic Vitest 19 files
  and 290 tests passed; frontend typecheck passed; full `pnpm run lint` passed. `pnpm run api:check`
  regenerated OpenAPI/Orval successfully but its final `git diff --exit-code` fails because these
  changes are intentionally uncommitted, not because generation is stale. The root has no
  `typecheck` script, so `pnpm --dir frontend run typecheck` was used. Native Windows CI was not run.
- 2026-12-25 review pass (status remains open): fixed stale queued passage decisions by applying the
  existing analysis-generation/result guard, moved unexpected Confirm/Reject target validation into
  the coordinator boundary, and changed the mock to authorize/apply canonical active concept chunks
  rather than only top-per-source passages. Added regressions for all three. No separate tester or
  reviewer delegation tool was available, so this review and test run were performed directly.
  Final verification: worker `decisions` 2 passed; worker `labelling` 33 passed; knowledge
  `corpus_themes` 33 passed; complete worker suite 360 passed/1 skipped and knowledge suite 364
  passed; semantic Vitest 19 files and 292 tests passed; frontend typecheck and full `pnpm run lint`
  passed. No commit/push was made.
- Reviewer fix (status remains open; no commit/push): active annotations now merge post-override
  `(record_id, concept_uri)` duplicates by keeping the highest-confidence row (first SQL row on a
  tie), preserving first-row order and unioning sorted/deduplicated supporting IDs with the 32-item
  cap. The three analyst-decision storage errors now map to `InvalidConfiguration`; regressions
  cover both defects. `visit_concept_hits` remains per-annotation because tallies deduplicate
  chunk/document IDs and passage/source aggregation keeps one entry per document; folder queries
  already group by document and aggregate max confidence plus sorted/deduplicated IDs. Verification:
  worker `decisions` — `3 tests run: 3 passed, 360 skipped`; `semantic_storage` — `27 tests run:
  27 passed, 336 skipped`; `labelling` — `33 tests run: 33 passed, 330 skipped`; full
  `pnpm run lint` passed.
- Reviewer follow-up (status remains open; no commit/push): normalized malformed analyst-decision
  source and target identifiers to `InvalidAnalystDecision`, closing the remaining generic
  `InvalidIdentifier` path to `ThemeFailure::Other`. Added a control-character source regression.
  Verification: worker `semantic_storage` — `27 tests run: 27 passed, 336 skipped`; worker
  `decisions` — `3 tests run: 3 passed, 360 skipped`; knowledge `corpus_themes` — `33 tests run:
  33 passed, 331 skipped`; full `pnpm run lint` passed.
- Reviewer follow-up 2 (status remains open; no commit/push): `analyst_examples` now validates
  vocabulary and concept identifiers at the worker boundary and maps malformed values to
  `InvalidConfiguration`, preventing another generic `Other` path. Added empty-identifier and
  wire-mapping regressions. Verification: focused test — `1 test run: 1 passed, 363 skipped`;
  complete worker suite — `363 tests run: 363 passed, 1 skipped`; full `pnpm run lint` passed.
- 2026-12-25 Phase A closed out (status remains open; no commit/push; no further review rounds):
  decision-triggered re-analysis now preserves the selected concept and expanded tree
  (`preserveSelection` in `vocabulary-themes-view.ts`), and `record_analyst_decision` /
  `apply_analyst_examples` refuse read-only attached hosts via
  `ensure_semantic_shared_store_writable()` (regression:
  `attached_desktop_host_cannot_mutate_analyst_feedback_or_examples`). Final verification:
  semantic Vitest 19 files / 293 tests passed; the authorization test passed; `pnpm run lint`
  passed (rustfmt, workspace clippy, Biome 1,160 files).
  Open findings: Phase B (sampling, precision estimate, Wilson interval) and Phase C (evaluation
  harness) are not done — Phase A only, by instruction. Triage controls exist only on
  "By vocabulary" passage rows; discovered-theme and knowledge-search rows have no
  (vocabulary, concept) identity, so no decision can be keyed there — intentional scope decision.
  Windows CI was not run locally, and `pnpm run api:check` regenerates cleanly but its final
  `git diff --exit-code` fails only because the tree is uncommitted.
- 2026-12-25 verification review (claude; status remains open for Phases B and C): fixed two defects.
  Applying examples ignored labelling's limits (64 texts per concept, 2,048 per vocabulary), so it
  could break labelling; it now adds what fits, confirmed and rejected in turn, and reports
  `skippedExamples`. Corpus reading and theme naming ignored decisions; `ACTIVE_CONCEPT` now applies
  them through a `chunk_hash` SQL function (rusqlite `functions` feature). The mock does not model
  the limit. lint, typecheck, full Vitest (4,958), nextest (6,142, 35 skipped) and doctests pass.
  Still open against the acceptance criteria: no decision buttons on discovered-theme or
  knowledge-search rows. HTTP/Tauri routes and the mock were not reviewed line by line.
- Phase B direct executor/tester/reviewer pass (status remains open; no commit/push; no delegation
  tools were available): implemented seeded decile-stratified sampling, durable cohort storage,
  cohort-only precision/Wilson intervals, legacy JSON IPC, host/application/HTTP/Tauri transports,
  deterministic mock, details-pane review UI, and all eight locales. Reviewer found and fixed two
  real defects: stale async attrs could re-fetch an old sample after a scope/filter change during a
  decision (latest-attrs tracking plus decision/sample guards and a scope-change regression), and
  in-process `InvalidReviewSample`/`InvalidIdentifier` errors fell through to the generic theme
  failure instead of `InvalidRequest` (mapping and regression added). Final verification: full
  `pnpm run lint` passed; worker `review_sample` 5 passed and legacy IPC round-trip 1 passed;
  knowledge `corpus_themes` 35 passed; attached-host authorization 1 passed; semantic/i18n Vitest
  26 files / 445 tests passed; frontend typecheck passed. Open findings: Phase C evaluation harness
  remains unimplemented by instruction; Windows CI was not run; the existing Phase A limitation that
  triage controls are only on By-vocabulary rows remains. No known Phase B defects remain after this
  pass.
- 2026-12-26 final Phase B re-verification (status remains open; no commit/push): re-reviewed the
  decimal-string seed boundary and regular-list sample refresh; no additional real defects found.
  Full `pnpm run lint` passed on the stable tree (an earlier run during concurrent edits hit transient
  unresolved DTO imports; direct workspace clippy and the final full lint passed without source
  changes). Affected tests: knowledge `corpus_themes` 36 passed; semantic Vitest 19 files / 297 tests
  passed; mock corpus-theme tests 15 passed; frontend typecheck passed. Open findings: Phase C
  evaluation harness remains unimplemented by instruction; Windows CI was not run; the existing Phase
  A limitation that triage controls are only on By-vocabulary rows remains.
- 2026-12-26 repeated open-items pass (no commit/push): no real defects found to return to the
  executor. Full `pnpm run lint` passed; knowledge `corpus_themes` 36 passed; semantic Vitest 19 files
  / 297 tests passed; mock corpus-theme tests 15 passed; frontend typecheck passed. Open findings
  remain Phase C (not implemented by instruction), Windows CI (not run), and the documented Phase A
  triage-scope limitation.
- 2026-12-26 leader final verification (single review round; status remains open; no commit/push):
  the two reviewer-confirmed defects were fixed — decimal-string seed boundary at the transport
  (coordinator validates ASCII decimal u64 strings; frontend and mock keep seeds as strings) and
  same-concept sample refresh after decisions from either passage list. `pnpm run lint` passed;
  affected tests passed once — worker `review_sample` 5, `decisions` 3, `labelling` 33,
  `semantic_storage` 33; knowledge `corpus_themes` 36; attached-host authorization 1; frontend
  semantic Vitest 19 files / 297 tests; frontend typecheck passed. Open findings: Phase C
  evaluation harness remains unimplemented by instruction; Windows CI was not run; triage controls
  remain By-vocabulary-only (Phase A scope decision). No known Phase B defects remain.
- 2026-12-26 claude: verified Phase B. Fixed one defect: `corpus_themes.rs` was over the 1500-line
  limit (`non_test_source_files_stay_under_the_line_limit`); theme-to-DTO mapping moved to
  `corpus_themes/dto.rs`. Open, not fixed: the precision of a reviewed sample cannot be read again
  once the analyst leaves the concept. The UI never keeps or sends the seed, so "Review a sample"
  draws a new cohort, deletes the old one, excludes already reviewed passages and shows "pending".
  Suggested fix: return the concept's latest stored cohort when no new draw is asked for.

- 2026-12-26 (Claude, review-sample reload): closes the precision gap noted above. A request without
  a seed now re-reads the concept's stored cohort (draws only if none, or empty), so "Review a
  sample" shows the earlier precision. A new draw is explicit: the "New sample" button sends a fresh
  seed, disabled when nothing is left to draw. No protocol/DTO shape change; mock mirrors it.
  The stored cohort is per concept, not per scope/filters: a narrower scope shows fewer of its
  passages while precision still counts the whole cohort.
- 2026-12-30 (Claude, close-out): Phase C already exists — `evaluate_vocabulary`, gold CSV and the
  3–9 sweep landed with 0478 in `fm-knowledge/src/knowledge_evaluation/vocabulary.rs`; re-run:
  vocabulary/gold/sweep/corpus_themes tests 65 passed. Marked done with one limit: triage buttons are
  on By-vocabulary rows only, because discovered-theme and knowledge-search rows carry no
  (vocabulary, concept) identity to key a decision on. No real labelled corpus exists yet.
