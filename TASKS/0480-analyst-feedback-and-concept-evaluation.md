# 0480 Analyst feedback, calibration and per-concept precision

Status: open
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
