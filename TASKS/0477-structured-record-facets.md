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
- Storage: `crates/fm-semantic-worker/src/semantic_storage/` (chunk rows, generations,
  `helpers.rs`, `types.rs`, and `reader.rs`).
- Ingestion: `crates/fm-semantic-worker/src/ingestion/` (`coordinator.rs` for the ingest
  signature and `helpers.rs` for coverage diagnostics).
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
- 2026-12-23 Spark: Phase A implemented, uncommitted. The 0487 module split is reflected in the
  Start here paths above. `FacetType` is mirrored in the library and conversion mapping types to
  preserve their existing serde-only contract without adding a crate dependency. Standard mapped
  fields use canonical `published_at`, `source`, and `reference` keys; custom facet keys retain
  their JSON paths. Unmapped legacy JSONL conversion remains unchanged. Facets are separate from
  unit/chunk embedding input and are inherited by split chunks. Custom facet keys that also name a
  title, body, or extra key are rejected instead of silently dropping searchable text; `keep`-only
  fields may also be facets. Legacy standard date/source/reference roles may overlap title/body/extra
  and retain their pre-Phase-A searchable text. Same-source type overrides are allowed, while
  duplicate keys and canonical output collisions are rejected.
- Phase A simplification (2026-12-24, uncommitted): removed job occurrence binding, the probe marker,
  and their race regressions. The original stat-stamp transition path and generation/signature
  diagnostics are retained.
- Phase A storage uses schema 11: nullable `records.record_line` plus `record_facets` rows keyed by
  chunk `record_id` (with document/line projections). Dates store Unix milliseconds in `value_num`
  and the original raw string in `value_text`; numbers use `value_num`, and text/category values use
  `value_text`. `CatalogReader::facets_for_record` exposes persisted rows only after the existing
  `QueryFilters` visibility check. Every array element is validated before a facet is stored;
  malformed, nested, non-scalar, blob, and oversized elements invalidate the facet and contribute to
  its diagnostic count. The Unix milliseconds cutoff is shared by facet parsing and display metadata.
  The mapping dialog shows automatic date/source/reference types and permits same-source overrides;
  it omits “No facet” for automatic roles rather than implying that an automatic facet was disabled.
  `job_facet_errors` is the per-job status projection, while `generation_facet_errors` is keyed by
  tenant/library/document/generation/`ingest_signature`. Unchanged reuse reads that exact generation
  and signature; it does not copy counts from another occurrence or from completion order. These
  diagnostics do not block unchanged-signature reuse, and media-only reconciliation leaves the
  previous root diagnostics untouched.
- Jobs retain their pre-existing tenant/library/document identity and progress fields. There is no
  job occurrence binding or probe marker. The pre-existing generation lookup remains occurrence
  scoped, and diagnostics are read using the exact reused generation and ingest signature.
  Stat-stamp probes use the original transition path.
- `JSONL_FACET_LAYOUT_VERSION` and the serialized facet mapping are in both window and whole-file
  ingest signatures, and whole-file mappings are applied as well as windowed mappings. Since 0487
  moved the summary UI out of `jsonl-index.ts`, that file owns facet mapping state and
  `semantic-library-management.ts` renders the structured root-status counts.
- Phase A tests cover all required date formats and invalid inputs, typed values/normalisation,
  unit and split-chunk inheritance, strict array-element diagnostics, mapping collisions and
  searchable-role conflicts, restart persistence, idempotent migration, generation/signature-scoped
  unchanged reuse, cross-window occurrence isolation, whole-file mapping/signatures, worker
  protobuf propagation, application aggregation, mapping dialog configuration, and root-summary
  rendering. Phase B filters/theme/vocabulary/date/source pickers are intentionally not implemented;
  task Status remains open.
- Final simplification verification (2026-12-24, uncommitted): worker 278 passed/1 skipped;
  conversion+library 336 passed/1 skipped; knowledge semantic indexing 4 passed; application semantic
  indexing 36 passed/1 skipped; scoped frontend 419 passed; full workspace 5,869 passed/34 skipped;
  workspace doctests passed; `pnpm run lint` passed. The full frontend run had one load-related
  theme-registry timeout (4,808 passed), which passed independently (9/9). API export/generation
  completed; `api:check` reached its expected final diff failure because the generated facet files
  are uncommitted. No commit or push was made.
- Phase A review fixes (2026-12-24, uncommitted): custom facet keys now reject NUL/ASCII controls
  in both Rust mapping validators and the dialog before enrolment; root aggregation exposes
  `invalid_facet_counts_truncated` through the report, root status, DTO, generated client, and UI
  when more than 64 distinct keys are dropped. The protobuf count comment includes invalid array
  elements, and the schema-10 fixture really drops facet tables and `record_line`. Scoped suites:
  946 conversion/library/worker/knowledge/protocol tests passed/2 skipped, 37 application semantic
  indexing tests passed/1 skipped, and 287 scoped frontend tests passed. `pnpm run lint` passed;
  full Rust 5,874 passed/34 skipped with doctests, and full frontend 4,811 passed. The script suite
  passed on rerun (250 passed/3 skipped); full `pnpm test` runs intermittently hit the unrelated
  native-SPA `kill EPERM` teardown, which passed independently. `api:check` regenerated successfully
  and reached its expected diff failure because generated files are uncommitted. Status remains open
  for Phase B; no commit or push was made.
