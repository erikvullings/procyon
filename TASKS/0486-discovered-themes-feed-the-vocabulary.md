# 0486 Discovered themes suggest new concepts

Status: open
Priority: low
Subsystem: semantic, frontend
Depends on: 0460

## Context
The two Themes modes do not talk to each other. "Discovered themes" (k-means) finds what the corpus
is about; "By vocabulary" finds what the investigator already expects. The interesting part for an
investigation is the overlap's complement: large clusters of *unmatched* chunks are narratives the
vocabulary does not cover yet. Review-only concept candidates already exist in
`semantic_vocabulary.rs` (accept/edit/reject).

## Acceptance Criteria
- A "gaps" panel: discovered clusters ranked by the share of their chunks with no active concept,
  each with label, size, representative passages and top sources.
- "Propose as concept": creates a review-only candidate in the chosen vocabulary with a suggested
  pref label and definition (side model, optional), the cluster's representative passages as
  examples (0478) and a suggested broader concept (nearest existing concept).
- Accepting a candidate bumps the vocabulary revision and triggers labelling (0485).
- Tests: a corpus with an uncovered cluster shows it first in the gaps panel; proposing creates a
  review candidate with examples.

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
