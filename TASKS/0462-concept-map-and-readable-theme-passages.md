# 0462 Concept map and readable theme passages

Status: done
Priority: medium
Subsystem: semantic, frontend
Depends on: 0460

## Context
User testing of the JSONL index (task 0455/0456/0459/0460):
- "By vocabulary" listed concepts only; the user expected a 2D cluster map in which the SKOS
  concepts are the tags.
- "Discovered themes" showed the same file name on every passage and "Documents in this theme",
  and the kept fields (channel.desc, subscribers, likes — identical for every record) before the
  record's text.
- Themes did not change after the 0459 layout change: the host asks the worker whether the
  *whole file* is unchanged before feeding any window, and that probe has no window, so the
  JSONL layout version (windows only) never invalidated it. Nothing was re-embedded.

## Acceptance Criteria
- The vocabulary view shows a PCA map: matched chunks (thinned) coloured by top-level concept, a
  grey sample of unmatched chunks, a legend that highlights a group, hover text, click selects
  the concept.
- Passage rows show the record title (JSONL) and the text first; kept fields are folded after.
- One source indexed as many windows is one row in "Documents in this theme".
- A JSONL layout bump re-indexes already indexed files.

## Agent Notes
- Worker: `vocabulary_themes.rs` `concept_map` (stratified: ≤700 matched at fixed stride, ≤300
  unmatched), `ConceptMapPoint`; `corpus_theme_ipc.rs` thins the map first when the response is
  too large. DTO `VocabularyMapPointDto` (+ generated client regenerated).
- `ingestion.rs` `ingest_signature` now includes the JSONL layout for the whole-file signature.
  User must let the re-index finish, then "Analyse again" for new themes (stored text of old
  windows still holds the channel/date/URL header until re-embedded).
- Passage title: `passageTitle` in `themes-view.ts` uses the record title (`sectionPath[0]`) when
  provenance has a line number.
- Only top-level concepts get a colour (readable with dozens of concepts); thresholds from 0460
  remain uncalibrated.
