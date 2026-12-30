# 0486 Discovered themes suggest new concepts

Status: done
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

## Start here
- Discovered themes: `crates/fm-semantic-worker/src/corpus_themes.rs`,
  `frontend/src/features/semantic/themes-view.ts`.
- Review candidates: `crates/fm-knowledge/src/semantic_vocabulary.rs` (candidate accept/edit/reject).

## Steps
1. Worker query: for each discovered cluster, the share of its chunks with no active concept
   annotation in the chosen vocabulary; return clusters sorted by unmatched share × size.
2. "Gaps" tab in the themes view: cluster label, size, unmatched share, 3 representative passages,
   top sources.
3. "Propose as concept": create a review candidate with pref label = cluster label, examples = the
   representative passages, broader = nearest existing concept by vector. If an LLM role is set,
   draft a definition with it; otherwise leave the definition empty.
4. Accepting a candidate bumps the revision (labelling follows via 0485).

## Verify
- Test: a fixture corpus with one uncovered cluster lists it first; proposing creates a candidate
  with examples.
- `cargo nextest run -p fm-semantic-worker`; `cargo nextest run -p fm-knowledge`;
  `pnpm --dir frontend exec vitest run src/features/semantic`; `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.

2026-12-30 (Claude): done.
- Worker `theme_gaps.rs` (`ThemeRequest::Gaps`): unmatched passages per theme, most first. Host `corpus_themes/gaps.rs`; ops `getThemeGaps`, `proposeThemeConcept`; panel `features/semantic/theme-gaps.ts` under the themes map.
- Candidates gained `examples` and `broader` (applied on accept, shown in Settings review).
- One proposal per theme: a candidate `theme-*` sharing most supporting passages is reused (also when rejected).
- Behaviour change: theme source search and gaps go stale on document changes only, no longer on relabelling (labels move no passage).

Not done / to watch:
- No LLM-drafted definition (optional in spec).
- Gaps and propose label synchronously; on a large corpus the panel waits for the whole pass, not cancellable.
- Accept outside the panel starts no labelling job; next vocabulary analysis labels it, like any vocabulary edit.
- In-process capability has no embedder: no broader suggestion there.
