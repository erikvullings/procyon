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

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
