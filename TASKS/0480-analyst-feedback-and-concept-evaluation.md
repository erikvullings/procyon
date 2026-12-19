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

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
