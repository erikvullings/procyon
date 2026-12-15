# 0456 Cluster the corpus by a user-supplied SKOS vocabulary

Status: done
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: 0284, 0187, 0455

## Context
The Themes view (0284) discovers themes bottom-up with k-means. An investigator (e.g. police reviewing
YouTube transcripts of dubious channels) instead has a list of themes of interest, expressed as a SKOS
concept scheme, and wants to know which of them occur in the corpus and *which documents* carry them.
Vocabularies already import, attach and label chunks by embedding match (0187); there is no
corpus-level view grouped by those concepts.

## Acceptance Criteria
- The Themes view offers a mode "By vocabulary": pick an imported vocabulary, get one row per concept
  (and its narrower concepts rolled up) with: chunk count, document count, share of corpus, top
  documents with a passage and provenance (line for JSONL), plus "unmatched".
- Uses the active concept annotations (confidence-thresholded); documents may carry several concepts.
- Opens a concept's documents in a Knowledge Search tab like the existing theme filter.
- An example Dutch SKOS (subversive/extremist themes) ships as docs + test fixture, imports with the
  documented `procyon-skos-1`/SKOS subset, and is exercised by an automated test.
- API/DTOs regenerated via pnpm, mock/http/tauri parity, i18n in 8 locales.

## Implementation Notes
- Worker: `corpus_theme_storage.rs` already joins active `concept_annotations`.
- Application mapping: `fm-knowledge/src/corpus_themes.rs`.

## Agent Notes
- 2026-12-13 claude: created; starts after 0455.
- 2026-12-13 claude: done. Worker `vocabulary_themes.rs`: one ordered pass over the vocabulary's active
  annotations (no vectors), exact distinct chunk/document counts, hierarchy roll-up (cycle-safe),
  bounded best-document passages and source ids per concept; `ThemeRequest::Concepts` over the
  existing JSON-in-protobuf envelope (no proto change), thinning in `encode_response_bounded`. Host:
  `CorpusThemeCapability::vocabulary_themes` (default Unavailable), coordinator, DTOs, route
  `POST /api/v1/semantic/themes/vocabulary`, Tauri command, mock/http/tauri client, Themes tab
  "By vocabulary" (`vocabulary-themes-view.ts`, tree model + tests). Dutch example vocabulary
  `docs/examples/subversieve-themas-nl.skos.json` (test imports it) and `docs/vocabulary-themes.md`.
  Limits: relies on the 0187 labelling phase (vocabulary must be attached); lists bounded, no CSV
  export of per-concept documents yet; example SKOS is illustrative, not validated. Not verified: real
  IPC worker run with EmbeddingGemma/E5 on the YouTube corpus.
- (2026-12-15) Correction: this task assumed the 0187 labelling phase publishes concept annotations
  after indexing. It never did (only tests called `stage/publish_concept_annotations`), so the view
  could only show "no match". Fixed by 0460.
