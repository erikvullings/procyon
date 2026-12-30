# 0482 Message-level results with "why it matched"

Status: done
Priority: medium
Subsystem: frontend, semantic, backend
Depends on: 0478

## Context
Labels attach to chunks. A JSONL record is never packed with another record (each has its own
`record {line}` boundary), but a long record — a YouTube transcript — becomes many chunks. The
investigator thinks in *messages*: "this video carries complotdenken in 7 places, most strongly
at 12:40". Today the list shows chunks, and nothing says why a passage matched.

## Acceptance Criteria
- A "Messages" mode for a concept: one row per record with its strongest passage, the number of
  matching chunks, the share of the record they cover, the record's facets (date, source, reach)
  and its stance (0479). Sorting by strength, count, date or reach.
- Opening a record shows all its matching passages in order, with jump links, and the full text
  around each.
- Every passage shows **why**: the label or example it was closest to, its score against the
  concept threshold, and lexical hits highlighted in the text (0478 stores this). The sentence
  with the highest similarity is highlighted inside the chunk (sentence-level re-scoring in the
  worker on demand, bounded).
- Transcripts with timestamps: if the record has a timestamped transcript field, the passage shows
  the time and the reference opens the original at that time where the URL scheme allows it
  (YouTube `t=`).
- Tests: a record with three matching chunks is one row with count 3; the explanation names the
  closest label.

## Start here
- `frontend/src/features/semantic/vocabulary-themes-view.ts` (passage list),
  `vocabulary-themes-model.ts`.
- Annotation evidence fields added by 0478 in `crates/fm-semantic-worker/src/semantic_storage.rs`.

## Steps
1. Worker query `records_for_concept(vocabulary, concept, filters, sort)` returning per record: id,
   title, facets, best chunk (text + location), matching chunk count, covered share, stance (0479).
2. Add a "Messages | Passages" toggle; Messages lists records (virtualised), sortable by strength,
   count, date, reach.
3. Record detail: all matching passages in document order with jump links.
4. "Why" line per passage from the stored evidence: closest label/example, score vs threshold,
   lexical terms highlighted.
5. Sentence highlight: worker endpoint `best_sentence(chunk_id, concept)` splits the chunk into
   sentences, embeds them (max 40 sentences), returns the best one's offsets.
6. Timestamped transcripts: if the record has a transcript with timestamps (a mapped facet
   `timestamps` or `[mm:ss]` markers), show the time and append `t=<seconds>` to YouTube references.

## Verify
- Tests: a record with three matching chunks shows as one row with count 3; explanation names the
  closest label; sentence offsets fall inside the chunk.
- `cargo nextest run -p fm-semantic-worker`; `pnpm --dir frontend exec vitest run src/features/semantic`;
  `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-30 claude: done. Worker `concept_records.rs` (one row per record, 200 rows, 50 strongest
  passages when opened, answer kept under 700 KiB); host `fm-knowledge/src/corpus_themes/records.rs`
  (stance verdicts, best sentence); UI `concept-records*.ts`, `passage-highlight.ts`, Passages |
  Messages toggle. Deviations and gaps:
  - list is capped, not virtualised; narrowing by facets is how to see the rest.
  - no `best_sentence` worker endpoint: the host embeds the sentences and returns the sentence text,
    not offsets; looked up for the first 10 passages of an opened record.
  - only `[mm:ss]` markers; no `timestamps` facet mapping.
  - opened record shows each matching chunk whole, not the record's text around it.
  - highlights the closest label only, not other stored lexical terms.
  - Messages has no stance filter; a record shows the verdict of its strongest passage.
  - not tried with a real model or on Windows.
