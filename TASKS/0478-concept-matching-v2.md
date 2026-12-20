# 0478 Better concept matching: several vectors, examples and coded terms

Status: open
Priority: high
Subsystem: backend, semantic
Depends on: 0460

## Context
0460 embeds each concept's pref labels, "pref: definition" and alt labels, **averages them into one
vector**, and matches chunks above `median + 6·MAD` of that vector's scores. For the themes an
investigator cares about this is weak:
- Averaging blurs distinct expressions of one concept ("geheime elite" and "Illuminati" pull the
  mean somewhere neither passage is). A chunk close to one label is not close to the mean.
- Abstract concepts ("ondermijning van vertrouwen in instituties") are poorly described by a
  label; a few real example passages describe them far better.
- Coded language and dog whistles (numbers, emoji, misspellings, in-group terms) have weak or
  misleading embeddings; they need exact or fuzzy lexical matching. The hybrid BM25 index already
  exists for knowledge retrieval (`knowledge_retrieval.rs`) but labelling uses vectors only.
- There is no way to say "not this": passages that are near a concept but are not it.
- Thresholds (`spread_factor = 6`, `min_score = 0.2`, 3 concepts per chunk) are uncalibrated.

## Acceptance Criteria
- A concept is a *set* of vectors: each pref/alt label, the definition, and each example. A chunk's
  concept score is the max (or a soft-max) over the set, not the cosine with the mean. Background
  median/MAD is computed on that score.
- The `procyon-skos-1` format and the importer support `skos:example` and `skos:hiddenLabel`, plus
  an extension for **negative examples**. A chunk closer to a negative example than to the best
  positive one does not match.
- Hidden labels (and alt labels the person flags "exact") match lexically through the existing
  full-text index, with word-boundary, case- and accent-folding and optional fuzzy distance. A
  lexical hit is a match on its own (with confidence from the lexical rank); vector and lexical
  evidence are fused per chunk.
- Each annotation records *why*: which label/example scored highest, the score, the threshold, and
  whether it was lexical, vector or both (feeds 0482).
- `LabellingConfig` is exposed per vocabulary (advanced settings) and per concept (spread factor).
- Evaluated with the 0480 harness on a labelled sample of the YouTube corpus: report precision and
  recall per concept against 0460's method; the new method becomes default only if it wins.

## Implementation Notes
- Vector count grows: send concept vectors once per vocabulary revision and keep them in the worker
  (see 0483), not in every request.
- The old 0187 `fm-knowledge::label_chunks` with fixed thresholds is no longer called by the app;
  remove it or route it through the worker implementation so there is one labeller.

## Start here
- `crates/fm-semantic-worker/src/vocabulary_labelling.rs`: `LabellingConfig`, `spread_factor`,
  `label_vocabulary` (~158).
- Concept embedding text: `crates/fm-knowledge/src/corpus_themes.rs` (concept vectors).
- SKOS model and import: `crates/fm-knowledge/src/semantic_vocabulary.rs` (`SKOS_FORMAT`,
  `label_chunks` — the unused 0187 labeller).
- Lexical index: `crates/fm-semantic-worker/src/knowledge_retrieval.rs` (hybrid search).
- Example vocabulary: `docs/examples/subversieve-themas-nl.skos.json`.

## Steps
Phase A (one PR): several vectors per concept. Phase B: examples and negative examples. Phase C:
lexical matching. Phase D: evaluation and default switch.
1. Phase A: change the concept input from one averaged vector to `Vec<ConceptVector { kind:
   PrefLabel|AltLabel|Definition|Example|NegativeExample, text, vector }>`. Score of a chunk for a
   concept = max cosine over positive vectors. Keep the median/MAD threshold, computed on this score.
2. Unit-test in `vocabulary_labelling.rs`: a chunk close to one alt label but far from the mean
   matches with max, not with mean.
3. Phase B: extend `procyon-skos-1` with `example: [string]` (maps `skos:example`), `hiddenLabel:
   [string]`, and `procyonNegativeExample: [string]`. Update the importer, exporter and docs
   (`docs/vocabulary-themes.md`). A chunk whose best negative score exceeds its best positive score
   does not match.
4. Phase C: for `hiddenLabel` (and alt labels flagged `exact: true`) run a lexical query on the
   existing full-text index (word boundaries, case and accent folding). A lexical hit is a match with
   confidence from its rank. Fuse per chunk: `score = max(vector_score_normalised, lexical_score)`;
   record which fired.
5. Store per annotation: `evidence_kind` (vector/lexical/both), `best_label_text`, `score`,
   `threshold`. Add these fields to `ConceptAnnotation` in `semantic_storage.rs`.
6. Expose `LabellingConfig` per vocabulary in advanced settings
   (`frontend/src/features/settings/semantic-vocabulary-management.ts`).
7. Phase D: run 0480's evaluation on a labelled sample; switch the default only if F1 improves.
8. Delete `label_chunks` from `semantic_vocabulary.rs` if nothing calls it.

## Verify
- `cargo nextest run -p fm-semantic-worker labelling`
- `cargo nextest run -p fm-knowledge vocabulary`
- `pnpm --dir frontend exec vitest run src/features/semantic`
- `pnpm run lint`

## Out of scope
- Model-based verification (0479). Feedback UI (0480).

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
