# 0456 Cluster the corpus by a user-supplied SKOS vocabulary

Status: open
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
