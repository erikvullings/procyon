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
- `cargo nextest run -p fm-semantic-worker corpus_themes::tests::labelling`
- `cargo nextest run -p fm-knowledge vocabulary`
- `pnpm --dir frontend exec vitest run src/features/semantic`
- `pnpm run lint`

## Out of scope
- Model-based verification (0479). Feedback UI (0480).

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-24 Phase A (Status remains open; changes intentionally uncommitted): `ConceptVector`
  now carries `uri`, `kind`, `text` and `vector`. The host uses typed `ConceptText` entries and
  embeds every label/definition separately instead of averaging them; the labelling digest is
  versioned `concept-labelling/2`. The worker groups vectors by concept URI, normalises each one,
  and uses the maximum cosine over PrefLabel/AltLabel/Definition vectors in both the background
  median/MAD pass and chunk matching. Example and NegativeExample are transport placeholders only:
  no Phase B example import/negative veto, Phase C lexical matching, annotation evidence fields,
  settings UI, or Phase D default switch was added. Protobuf kind/text fields were regenerated by
  the existing `build.rs` prost mechanism; missing legacy kinds default to PrefLabel.
- 2026-12-24 final verification on this tree:
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-semantic-worker labelling` — 9 passed,
    299 skipped (includes the max-vs-mean regression and multi-vector protobuf round trip).
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-knowledge vocabulary` — 9 passed,
    314 skipped.
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run --workspace --no-fail-fast` — 5,915 passed,
    34 skipped (1 slow).
  - `PATH="$HOME/.cargo/bin:$PATH" cargo test --doc --workspace` — passed.
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-test-support --no-fail-fast` — 13 passed.
  - `PATH="$HOME/.cargo/bin:$PATH" cargo check -p fm-semantic-protocol` — passed (protobuf
    regeneration).
  - `PATH="$HOME/.cargo/bin:$PATH" pnpm run lint` — passed (rustfmt, workspace clippy and Biome;
    1,137 files checked). No frontend files changed, so no scoped frontend test was needed.
- 2026-12-24 Phase A review fixes (Status remains open): added negotiated
  `MultiVectorLabelling`; old typed and legacy-only workers now reject labelling before RPC, and
  the host checks that capability before embedding so an old worker cannot receive the new RPC.
  Added independent total-vector (2,048) and per-concept (64) bounds before worker grouping and
  host embedding, retaining the 512 distinct-concept limit. Added repeated-URI, old-worker,
  protobuf unspecified-kind and legacy omitted-kind regressions. Verification on this tree:
  scoped worker/knowledge/protocol tests and `corpus_themes::tests::labelling` passed;
  `pnpm run lint` passed; full workspace nextest passed 5,922 tests with 34 skipped;
  workspace doctests passed.
- 2026-12-24 Phase A blocker fix (Status remains open for later phases; changes intentionally
  uncommitted): `CorpusThemeCapabilityError::LabellingUnsupported` distinguishes an old or
  unsupported multi-vector worker from ordinary embedding unavailability. The coordinator fails
  closed for the former and for an active generation after ordinary labelling unavailability,
  while a genuinely unlabelled analysis retains the 0460 "not labelled" fallback. Restored the
  fallback regression, added an active-generation regression, and preserved the real published
  `/1` old-worker regression plus the distinct-URI 2,079-vector total-bound tests in both host
  and worker. The stale worker-client comment now describes the final fallback behavior.
  Verification on this tree:
  - scoped worker/knowledge tests passed: worker `labelling` 13, worker `corpus_themes::tests::labelling` 4,
    knowledge `vocabulary` 9, knowledge `corpus_themes::tests` 17; distinct-URI bound tests 2.
  - `pnpm run lint` passed (rustfmt, workspace clippy and Biome; 1,137 files checked).
  - `pnpm --dir frontend exec vitest run src/features/semantic` — 18 files and 285 tests passed.
  - `cargo nextest run --workspace --no-fail-fast` — 5,926 passed, 34 skipped (1 slow).
  - `cargo test --doc --workspace` — passed.
- 2026-12-24 Phase B (Status remains open; changes intentionally uncommitted): `procyon-skos-1`
  concepts now round-trip optional `example` (`skos:example`), `hiddenLabel`, and
  `procyonNegativeExample` string arrays through the authoritative model and DTO, with text
  validation and backward-compatible defaults. The host embeds examples as `Example` and negative
  examples as `NegativeExample`; hidden labels are retained only for Phase C lexical matching.
  The worker's positive maximum includes `Example`, and matching returns no candidate when the best
  `NegativeExample` cosine is strictly greater than the best positive cosine. Background median/MAD
  remains based on positive scores. Added negotiated `ExampleVectorLabelling` capability so clients
  reject Phase A workers before RPC, and advanced the labelling digest to `concept-labelling/3`.
  Regenerated OpenAPI/Orval artifacts with the existing scripts; protobuf DTOs were regenerated by
  `build.rs`. No lexical matching, Phase D evaluation/default switch, or 0479/0480 UI was added.
  Final verification on this tree:
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-semantic-worker labelling` — 17 passed,
    301 skipped (includes example scoring, unit and public-service negative veto regressions, and
    old-worker compatibility).
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-knowledge vocabulary` — 10 passed,
    320 skipped (includes SKOS example/negative/hidden-label round trip).
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-knowledge corpus_themes::tests::labelling` —
    10 passed, 320 skipped (includes host example/negative kinds and hidden-label exclusion).
  - `PATH="$HOME/.cargo/bin:$PATH" pnpm run lint` — passed (rustfmt, workspace clippy and Biome;
    1,137 files checked).
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run --workspace --no-fail-fast` — 5,932 passed,
    34 skipped (2 slow).
  - `PATH="$HOME/.cargo/bin:$PATH" cargo test --doc --workspace` — passed.
  - `pnpm --dir frontend exec vitest run src/features/semantic` — 18 files and 285 tests passed.
  - `pnpm --dir frontend run typecheck` — passed.
  - `pnpm run api:export` and `pnpm run api:generate` — passed; generated API artifacts updated.
