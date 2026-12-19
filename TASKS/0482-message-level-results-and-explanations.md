# 0482 Message-level results with "why it matched"

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
