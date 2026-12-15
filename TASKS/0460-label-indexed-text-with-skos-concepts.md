# 0460 Label indexed text with the concepts of a SKOS vocabulary

Status: done
Priority: high
Subsystem: backend, semantic
Depends on: 0456, 0459

## Context
0456's "By vocabulary" view counts the *published concept annotations* of a vocabulary. Nothing in
the app ever published any: `stage_concept_annotations`, `publish_concept_annotations` and
`label_chunks` (0187) were only called from tests. In the real app the view could only answer
"0 of N documents match a concept", with a poll-like flicker and no way to fix it (attaching a
vocabulary to a workspace or root never labelled anything).

## Acceptance Criteria
- Opening "By vocabulary" labels the scope's indexed chunks with the vocabulary's concepts when
  that has not been done for the current documents and concept texts, then shows the counts.
- Repeating the analysis on an unchanged index and vocabulary does not recompute the labels.
- Changing a concept's labels/definition, or adding/removing/changing documents, relabels once.
- The view no longer re-analyses every time its parent repaints.

## Implementation Notes
- Host (`fm-knowledge/src/corpus_themes.rs`): `CorpusThemeCoordinator::analyze_vocabulary` calls
  `CorpusThemeCapability::label_vocabulary` first. `SemanticCorpusThemeCapability` embeds each
  concept's texts (every pref label, "pref: definition", every alt label) as *queries* with the
  library's own model through the existing text-embedding route, averages and normalises, and sends
  `ThemeRequest::LabelConcepts` (JSON-in-protobuf envelope, no proto change). A capability that
  cannot embed answers `Unavailable` and the analysis falls back to "not labelled".
- Worker (`fm-semantic-worker/src/vocabulary_labelling.rs`): streams the scope's stored chunk
  vectors twice. Pass 1 samples up to 20 000 chunks to get, per concept, the background median and
  scaled MAD of its cosine scores. A chunk matches a concept at `median + 6·MAD` (and at least a
  raw cosine of 0.2); each chunk keeps its 3 furthest-above-threshold concepts. Median/MAD, not
  mean/σ: a concept a quarter of the corpus is about must not raise its own threshold.
  Raw cosines are not comparable across models or concepts (E5 vs Gemma, short label vs passage).
- The result is one complete annotation generation, staged and published atomically
  (`next_concept_generation` in `semantic_storage.rs`). An in-memory memo `(tenant, library,
  vocabulary, scope key) → (request digest, documents revision)` makes a repeat free; a worker
  restart forgets it and labels once more.
- Limits: ≤512 concepts per vocabulary and ~900 KB of request (the IPC message budget is 1 MiB, so
  roughly 70 concepts at 1 024 dims … 300 at 256 dims); larger vocabularies are refused with a
  typed invalid-configuration error. Labelling a *subset* scope replaces the vocabulary's whole
  generation for the tenant/library; the broader scope is relabelled when next analysed.
- Frontend: `vocabulary-themes-view.ts` compared the scope by identity and the parent builds a
  fresh scope object every repaint, so each redraw restarted the analysis (the ~4 s flicker). It
  now compares a JSON signature. New `themes.vocabularyAnalyzing` message in all eight locales;
  `vocabularyUnlabelled` reworded (labelling is automatic now).

## Agent Notes
- Done. Tests: worker `labelling_*`, `repeating_a_labelling_*`; IPC round trip in
  `tests/corpus_theme_ipc.rs`; host `corpus_themes::tests::labelling::*`; frontend regression
  `does not analyse again when the parent repaints with an equal scope`.
- NOT calibrated on real data: `spread_factor = 6`, `min_score = 0.2`, 3 concepts per chunk are
  defaults chosen from the score distribution argument above. Check against the YouTube file's
  Dutch vocabulary (`Subversieve thema's`) and expose `LabellingConfig` if they need tuning.
- Not done: progress reporting during the first labelling (one long request, spinner only);
  labelling is not triggered by indexing or attaching, only by opening the vocabulary view.
- This changes the `fm-semantic-worker` closure: re-sign the Gemma candidate after merge
  (`pnpm run release:preflight`).
