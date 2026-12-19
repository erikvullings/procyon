# 0477 JSONL record fields as typed facets

Status: open
Priority: high
Subsystem: backend, semantic
Depends on: 0455, 0457

## Context
The JSONL mapping (0455) names `title`, `source`, `reference`, `date`, `extra` and `keep` keys. The
converter puts title, channel and date into the unit's *section path* as display strings
(`formats/jsonl.rs`, `MAX` length per element), and `keep` fields are stored for display only. None
of them is a typed, queryable value. So the analyses an investigator asks first — *when* did a theme
rise, *which channels* carry it, *how far* did it reach — cannot be answered: the themes and
knowledge search have no date, source or numeric filter, and no aggregation by them.

## Acceptance Criteria
- Per record (and inherited by its chunks), the worker stores typed facets: `published_at`
  (parsed from ISO 8601, RFC 2822, Unix seconds/ms, with the raw value kept), `source` (string,
  normalised for grouping), `reference` (URL or id), and any `keep` field the person marks as
  *numeric* (likes, views, subscribers) or *category* in the mapping dialog.
- Unparseable values are counted and shown in the enrolment summary, never silently dropped.
- Knowledge search, discovered themes and "By vocabulary" accept filters: date range, sources
  (include/exclude), numeric thresholds.
- Facets are part of the ingest signature, so changing the mapping re-indexes (0458/0462 logic).
- Storage migration with a layout version bump; existing indexes re-ingest once.
- Tests: mixed date formats; a filter by date range and source returns only matching records; an
  invalid date is reported.

## Implementation Notes
- Keep facets out of the embedded text (0459 stays true).
- The mapping dialog (`jsonl-index-dialog.ts`) shows a sample value per key and a type picker.

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review. Foundation for 0481 and 0484.
