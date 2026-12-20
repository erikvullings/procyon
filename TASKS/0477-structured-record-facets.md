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

## Start here
- Mapping: `crates/fm-semantic-library/src/jsonl_mapping.rs` (`JsonlRecordMapping`).
- Conversion: `crates/fm-semantic-conversion/src/formats/jsonl.rs` (builds units; `section_path` at
  ~289; boundary `record {line}` at ~303).
- Storage: `crates/fm-semantic-worker/src/semantic_storage.rs` (chunk rows, generations).
- Ingestion: `crates/fm-semantic-worker/src/ingestion.rs` (ingest signature).
- Wire format: `crates/fm-semantic-protocol/proto/semantic/v1/worker.proto` (regenerated, never
  hand-edit the generated Rust).
- Dialog: `frontend/src/features/semantic/jsonl-index-dialog.ts`, `jsonl-index.ts`.

## Steps
Phase A (one PR): typed facets stored. Phase B (one PR): filters in search and themes.
1. In `jsonl_mapping.rs` add `pub enum FacetType { Date, Text, Number, Category }` and a
   `facets: Vec<(String /*json key*/, FacetType)>` field on `JsonlRecordMapping` (serde default
   empty). `date`, `source` and `reference` keys map to `Date`/`Category`/`Text` automatically.
2. Add `crates/fm-semantic-conversion/src/facets.rs` with `pub enum FacetValue { Date { unix_ms: i64,
   raw: String }, Text(String), Number(f64), Category(String) }` and `fn parse_date(&str) ->
   Option<i64>` accepting RFC 3339, RFC 2822, `YYYY-MM-DD`, Unix seconds and milliseconds (numbers >
   10^11 are ms). Unit-test each format and 3 invalid inputs.
3. In `formats/jsonl.rs` attach `facets: Vec<(String, FacetValue)>` to each unit; count unparsable
   values per key in the conversion outcome.
4. In `semantic_storage.rs` add a table/column family `record_facets(document_id, record_line, key,
   type, value_num, value_text)`; chunks reference their record line. Bump the storage layout version
   and re-ingest on mismatch.
5. Include the facet configuration in the ingest signature in `ingestion.rs`.
6. Show unparsable counts in the enrolment summary (`jsonl-index.ts`).
7. Phase B: add `FacetFilter { key, op: Eq|In|Range|Gte|Lte, value }` to the knowledge search, theme
   and vocabulary-theme requests; apply it in `knowledge_retrieval.rs`, `corpus_themes.rs` and
   `vocabulary_themes.rs` before ranking. Add date-range and source pickers to `themes-view.ts` and
   `vocabulary-themes-view.ts`.
8. In the mapping dialog show a sample value per key and a type picker (Date/Text/Number/Category).

## Verify
- `cargo nextest run -p fm-semantic-conversion facets`
- `cargo nextest run -p fm-semantic-worker`
- `cargo nextest run -p fm-semantic-library`
- `pnpm api:export && pnpm api:generate && pnpm api:check`
- `pnpm --dir frontend exec vitest run src/features/semantic`
- `pnpm run lint`

## Out of scope
- Charts (0481). Embedding facet text (never; 0459 stays true).

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review. Foundation for 0481 and 0484.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
