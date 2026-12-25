# 0478 Better concept matching: several vectors, examples and coded terms

Status: done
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
- 2026-12-24 Phase C (Status remains open for Phase D; changes intentionally uncommitted): added
  opt-in lexical labels for `hiddenLabel` and `exactAltLabels`, separate from embedded `alt_labels`.
  Detailed alt-label objects normalize on import; matching uses authorized FTS candidates plus a
  complete-text normalized fallback, symbol-aware boundaries, case/accent folding and bounded fuzzy
  distance. FTS IDs are reauthorized against the exact `CorpusScope.source_ids` on one SQLite read
  snapshot before ranking, and labels beyond 4096 characters are verified over full chunk text.
  Vector and lexical scores fuse with `max((cosine+1)/2, lexical_rank_score)` and annotations retain
  `evidence_kind`, `best_label_text`, `score`, and `threshold`. Schema v12 adds those columns with a
  guarded one-time backfill and preserves legacy snake_case annotation JSON. Combined input bounds,
  cancellation, negative-example veto, emoji/`C++` behavior, and old-worker/config negotiation have
  regressions. The legacy `fm-knowledge::semantic_vocabulary::label_chunks` labeller was removed.
  Vocabulary-level `labellingConfig` is persisted and editable in advanced settings on both hosts;
  SKOS uses camelCase while legacy RPC/store JSON retains snake_case aliases. Mock import/export
  normalizes detailed labels and preserves config. Per-concept `spreadFactor` overrides are explicitly
  deferred to Phase D evaluation/default-switch work; no per-concept value is silently applied.
  OpenAPI/Orval artifacts were regenerated through the existing scripts. The oversized corpus-theme
  and SKOS modules were split by responsibility to satisfy the 0487 architecture line limit.
  Verification on this tree:
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-semantic-worker labelling` — 21 passed,
    314 skipped; additional lexical, authorization, long-text, cancellation and fusion regressions
    passed individually.
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-knowledge vocabulary` — 13 passed,
    326 skipped.
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-knowledge corpus_themes::tests::labelling`
    — 14 passed, 325 skipped.
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run -p fm-semantic-worker semantic_storage` —
    23 passed, 312 skipped.
  - `PATH="$HOME/.cargo/bin:$PATH" cargo nextest run --workspace --no-fail-fast` — 5,958 passed,
    34 skipped (1 slow).
  - `PATH="$HOME/.cargo/bin:$PATH" cargo test --doc --workspace` — passed.
  - `PATH="$HOME/.cargo/bin:$PATH" cargo check -p fm-semantic-protocol` — passed.
  - `pnpm --dir frontend exec vitest run src/features/semantic` — 18 files and 285 tests passed;
    settings and mock vocabulary tests brought the combined run to 20 files and 293 tests passed.
  - `pnpm --dir frontend run typecheck` — passed.
  - `pnpm run lint` — passed (rustfmt, workspace clippy and Biome; 1,138 files checked).
  - `pnpm run api:export` and `pnpm run api:generate` — passed. `pnpm run api:check` was also run;
    it regenerates successfully but its final `git diff --exit-code` fails because this review tree
    is intentionally uncommitted, not because generated artifacts are stale. It can be rerun after
    an independent review commit.
  - Native Zvec feature-runtime and Windows CI were not run locally.
- 2026-12-25 Phase C simplification (Status remains open; changes intentionally uncommitted):
  replaced the FTS candidate/rank path with authorized full-chunk streaming directly into lexical
  scoring (the vector-background pass remains separate), with no 64-hit candidate cap. Exact normalized matches score 1.0, accent-folded
  matches 0.9, and bounded fuzzy/edit-distance matches score below those exact forms; document
  order no longer affects confidence. Fusion considers only fired vector evidence and derives
  score, label, and evidence kind from the winning channel. Cancellation is polled during setup,
  SQLite document enumeration, chunk scans, and before empty/memo returns. Backend and mock SKOS
  validation now agree on nulls, detailed-label booleans, language tags, required format/concepts,
  normalized-empty text, identifiers, and config bounds; DTO numeric annotations and generated
  OpenAPI/Orval artifacts were updated. Phase C importer tests were split to satisfy the architecture
  line limit. Final verification: scoped worker/knowledge/frontend tests passed; `pnpm run lint`
  passed; full workspace nextest passed 5,966 tests with 34 skipped; workspace doctests passed;
  full frontend Vitest passed 409 files and 4,886 tests; frontend typecheck passed. Native Zvec
  feature-runtime and Windows CI remain unrun. No commit or push was made.
- 2026-12-25 Phase C exact-only simplification (Status remains open; changes intentionally
  uncommitted): removed fuzzy/edit-distance scoring. Lexical matching now precomputes Unicode
  grapheme clusters and scans authorized complete chunk text with exact normalized matches at 1.0
  and accent-folded matches at 0.9, with no document-order relevance or hit cap. Keycap U+20E3,
  emoji modifiers, ZWJ/tag sequences and coded punctuation are preserved. Legacy
  `lexicalFuzzyDistance` remains wire-compatible but is ignored for matching, negotiation and
  digests. Unified bounded concept text for embedding/evidence and enforced vector dimensions/norms
  plus the shared 32 KiB evidence bound. Ported mock relationship/extension/16 MiB validation,
  canonical exact-label ordering and FEFF/whitespace/normalized-empty parity; updated docs and added
  regressions. Final verification: scoped worker/knowledge/frontend tests, `pnpm run lint`, frontend
  typecheck, full workspace nextest passed 5,973 tests with 34 skipped, workspace doctests, architecture
  tests passed 13, and full frontend Vitest passed 409 files and 4,899 tests. Native Zvec
  feature-runtime and Windows CI remain unrun. No commit or push was made.
- 2026-12-25 Phase C review fixes (Status remains open for Phase D; changes intentionally
  uncommitted): preserved root vocabulary extensions through DTO/OpenAPI/Orval and frontend mapping;
  restored 4096-character back-matter eligibility for snapshot counts/chunk visits while retaining
  complete text for lexical matching; gated vector capability checks on actual vector inputs at host
  and RPC; canonicalized mock map key order. Added regressions for legacy DTO defaults, indicators
  beyond the prefix, zero-text host inputs, and lexical-only old workers. Verification: scoped
  worker/knowledge suites passed 703 tests (1 skipped); focused frontend suites passed 44 tests;
  `pnpm run lint` and frontend typecheck passed; full frontend Vitest passed 410 files and 4,910
  tests; full workspace nextest passed 5,988 tests with 34 skipped; workspace doctests passed.
  Native Zvec feature-runtime and Windows CI remain unrun. No commit or push was made.
- 2026-12-25 Phase D evaluation harness (Status remains open for real labelled-sample evidence;
  changes intentionally uncommitted): added the evaluation-feature-only
  `knowledge_evaluation::vocabulary` module, re-exported through `knowledge_evaluation.rs`, with
  `GoldRow`, CSV file parsing, `evaluate_vocabulary`, per-concept confusion counts/precision/recall/F1,
  macro F1, and separate `unjudged_annotations` accounting. Gold CSV is
  `record_id,concept_uri,label` with binary `1|0` labels (the explicit `label(1|0)` header alias is
  also accepted). `evaluate_vocabulary_threshold_sweep` requires seven actual annotation generations,
  one for each spread factor 3–9, with the same method, request digest, and non-spread configuration;
  it deliberately does not rethreshold one generation without the worker's background median/MAD.
  The `_in_universe` variants additionally require an explicit corpus/scope `EvaluationUniverse` and
  its complete expected-pair set, independently established from the corpus inventory rather than
  inferred from the gold file. `compare_vocabulary_methods` requires an `AveragedVector0460`
  baseline, a `MultiVector` candidate, identical configurations, and explicit run provenance. Public
  comparisons are unverified: non-cloneable `RealLabelledSampleEvidence` is derived only inside the
  crate from the exact gold/universe/run comparison fingerprint, and attestation requires complete
  universe coverage with zero unjudged predictions on both sides. Serialized comparisons cannot carry
  that evidence forward. `default_switch_decision` therefore returns `InsufficientEvidence` for public,
  synthetic, incomplete, or mismatched comparisons, and only sealed exact-comparison evidence plus
  strict macro-F1 improvement can return `SwitchToCandidate`; ties/regressions keep 0460.
  No production default, per-concept override, OpenAPI/Orval artifact, or 0480 feedback UI was changed.
  Synthetic tests use a real temporary 10-row gold CSV file. At the fixed run, each concept has
  TP=2, FP=1, FN=1 (concept A TN=0, concept B TN=2), precision=recall=F1=2/3, macro F1=2/3, and one
  prediction outside the gold sample is reported as unjudged. The seven-point sweep has hand-checked
  macro F1 16/21 at factor 3 (A F1=6/7, B F1=2/3), 2/3 at factor 6, and 0.8 at factor 9; invalid
  CSV labels/duplicate pairs, missing/duplicate sweep factors, and method/config/request mismatches are
  rejected. The synthetic candidate comparison improves macro F1 by 2/15, but public evaluation remains
  `InsufficientEvidence`; unit-only sealed-evidence fixtures test strict improvement, exact-comparison
  binding, incomplete-universe rejection, and complete-gold policy branches without representing a real
  corpus evaluation. `LabellingConfig::default().spread_factor` is still 6.0.
  Exact blocker: this repository contains no labelled YouTube corpus and no real gold evaluation CSV
  for that corpus. Therefore no real 0460-versus-new F1 comparison or 3–9 YouTube threshold sweep has
  been run, and there is no evidence to switch the default or choose per-concept spread factors.
  Task 0478 remains open pending that real labelled sample; 0480 and later tasks were not started.
  Verification so far: `cargo nextest run -p fm-knowledge --features evaluation` passed 358 tests;
  `cargo nextest run -p fm-semantic-worker labelling` passed 30 tests; `pnpm run lint` passed;
  `cargo check -p fm-knowledge` passed; `cargo test --doc --workspace` passed;
  full `cargo nextest run --workspace --no-fail-fast` passed
  5,996 tests with 34 skipped (2 slow); `cargo nextest run -p fm-test-support --no-fail-fast`
  passed 13 architecture tests.
- 2026-12-25 Phase D blocker fix (Status remains open for real labelled-sample evidence; changes
  intentionally uncommitted): removed `spread_factor` from the host labelling request digest while
  retaining it in the worker's separate matching digest, so actual runs at factors 3–9 have compatible
  request provenance and still publish distinct generations. Added a coordinator-path regression using
  the captured host digests/configurations for all seven factors and a worker regression using one
  request digest across 3–9. Also rejected empty programmatic gold slices and replaced NUL-delimited
  gold/annotation keys with `(record_id, concept_uri)` tuples; request-consistency validation and the
  fail-closed real-sample attestation policy are unchanged. Verification: `cargo nextest run -p
  fm-knowledge --features evaluation` passed 361 tests; `cargo nextest run -p fm-semantic-worker
  labelling --no-fail-fast` passed 32 tests; `pnpm run lint` passed; full `cargo nextest run --workspace
  --no-fail-fast` passed 6,001 tests with 34 skipped (1 slow); `cargo test --doc --workspace` passed.
  No real labelled YouTube sample or default-switch evidence was produced.
- 2026-12-25 shared-harness note: `knowledge_evaluation/vocabulary.rs` is also the offline harness
  named by 0480 Phase C. This change adds only that harness and fail-closed default-switch logic;
  it does not add 0480's decision store, feedback UI, sampling, or task-status work. Status remains
  open pending real labelled-sample evidence and a trusted 0460 baseline.
- 2026-12-25 closed by the user's decision: the Phase D evaluation on a labelled YouTube sample is
  waived. Phases A-D are implemented; no real 0460-versus-new comparison or 3-9 threshold sweep was
  run, so the current method and `spread_factor` 6.0 are unmeasured. Per-concept `spreadFactor`
  overrides stay unimplemented (they were deferred to that evaluation). 0479 and 0482 are unblocked.
