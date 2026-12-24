# 0477 JSONL record fields as typed facets

Status: done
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
  rendering. Phase B filters/theme/vocabulary/date/source pickers are implemented below; final
  verification and Status are tracked in the Phase B note.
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
- Phase B design (2026-12-24, uncommitted): `FacetFilter` supports `Eq`, `In`, `Range`, `Gte` and
  `Lte`; `In` accepts a list or `{include, exclude}` for source/category selection, and `Range`
  accepts `{min, max}` for dates or numbers. Filters travel through knowledge draft/plan DTOs,
  worker retrieval requests and protobuf, and through `CorpusScope`/theme protobuf and legacy JSON.
  SQLite `record_facets` predicates run before knowledge candidate budgets/ranking and before corpus
  or vocabulary chunk population. Facet scopes overfetch candidates, include filters in theme cache
  identity, and do not persist filtered document centroids. The shared Mithril controls use UTC
  inclusive dates, source include/exclude values and numeric ranges, and feed analysis, status,
  source lookup, export and vocabulary requests through the existing browser/Tauri client DTOs.
- Phase B verification (2026-12-24, uncommitted): scoped conversion/worker/library/knowledge/
  transport/protocol tests = 1,114 passed/2 skipped; full workspace nextest = 5,884 passed/34
  skipped; workspace doctests passed. `pnpm --dir frontend exec vitest run src/features/semantic`
  = 274 passed; full frontend = 4,824 passed; frontend typecheck and `pnpm run lint` passed.
  `node --test scripts/*.test.mjs` = 250 passed/3 skipped. `pnpm api:export && pnpm api:generate`
  completed, and both OpenAPI parser tests passed. `api:check` was not run because the generated
  diff is intentionally uncommitted; rerun it after commit. Earlier full-suite OneDrive timeout
  flakes passed independently, and the final full workspace rerun was green. No commit or push was
  made.
- Phase B review fixes (2026-12-24, uncommitted): vocabulary labelling now validates and then uses
  the unfiltered authorized scope in both the coordinator and worker, so filtered analysis cannot
  replace global concept labels; knowledge IPC carries per-partition facet filters in
  `KnowledgeFilters`, including an actual protobuf scope-only round-trip. Two-sided ranges use only
  shared numeric/date interpretations and reject disjoint mixed bounds without opening a supplied
  side. Host DTO validation and typed `InvalidFacetFilter` IPC mapping return `InvalidRequest` for
  theme status, analysis, sources, export and vocabulary requests. SQLite bind budgeting includes
  base parameters and rejects oversized filter lists. Mock adapters now apply record facets before
  knowledge budgets and theme/vocabulary projections, preserve draft/plan facets and filter returned
  records, source IDs, map points and export counts. Quoted source lists preserve embedded commas.
  The corpus-theme tests moved to `corpus_themes/tests.rs` to satisfy the 1,500-line source-limit
  architecture check.
- Phase B review verification (2026-12-24, uncommitted): scoped worker/knowledge/transport/protocol
  tests = 785 passed/1 skipped; application semantic indexing = 38 passed/1 skipped; full workspace
  nextest = 5,894 passed/34 skipped and all doctests passed; full frontend = 407 files/4,829 passed;
  scripts = 250 passed/3 skipped; frontend typecheck, `pnpm run lint` and `git diff --check` passed.
  Review then found four Phase B blockers: retrieval facet errors became internal failures, mock
  projections were inconsistent, mode remounting hid active filter drafts, and completion metadata
  was premature. The fixes map both facet error forms to `InvalidRequest`, validate combined
  filters with the catalog base-parameter budget and reject invalid protobuf filters, derive all
  mock theme/vocabulary projections from one canonical chunk fixture, and keep facet drafts in
  parent state across mode remounts. Fresh verification: scoped worker/knowledge = 613 passed/1
  skipped; full workspace nextest = 5,898 passed/34 skipped and doctests passed; scoped semantic
  frontend = 341 passed; full frontend = 407 files/4,834 passed; TypeScript and `pnpm run lint`
  passed. The script suite had the known native-SPA `kill EPERM` teardown flake (249 passed/1
  failed/3 skipped), and its two tests passed independently. Status remains open pending Windows/
  Linux and post-commit `api:check`; no commit or push was made.
- Phase B latest review blocker fixes (2026-12-24, uncommitted): empty `In: []` now returns a
  false SQL predicate before allocating the facet key, so no unused bind remains; execution
  regressions cover knowledge, corpus-theme and vocabulary queries. `ThemesView` owns the draft
  and applied filters and passes them as controlled state to `VocabularyThemesPanel`, including
  vocabulary-originated changes and both mode-remount directions; returning to clusters reloads
  the filtered population. Mock analysis derives `noContent`/`insufficientContent` from filtered
  counts (the corpus minimum is six chunks), vocabulary reports `noContent` only for an empty
  population, and export rejects unavailable or empty theme selections. The vocabulary panel
  renders those typed outcomes, and leaving clusters or changing vocabulary filters invalidates
  stale cluster response, selection, dialog and export state. The integration fixture now uses
  matching filter values so source lookup exercises a nonempty filtered result.
- Phase B latest verification (2026-12-24, uncommitted): scoped facet worker tests = 23 passed;
  full worker = 298 passed/1 skipped; full workspace nextest = 5,901 passed/34 skipped and all
  doctests passed. Scoped semantic/client frontend tests = 346 passed; full frontend = 407
  files/4,839 passed; frontend typecheck, `pnpm run lint` and `git diff --check` passed. Scripts
  = 249 passed/1 failed/3 skipped because of the known native-SPA `kill EPERM` teardown flake;
  its isolated test then passed 2/2. Mock fingerprint salting was left unchanged. Status remains
  open pending Windows/Linux and post-commit `api:check`; no commit or push was made.
- Phase B final review blocker fixes (2026-12-24, uncommitted): `ThemesView` now invalidates the
  export dialog, result and in-flight export on every analysis reload, filter/mode invalidation and
  dialog close. `runExport` captures both the cluster-analysis generation and an independent export
  generation, checks the mode before applying success, failure or `onExported`, and cannot clear a
  newer export's state. Generic facet validation now compiles at the strictest catalog base offset
  (12), so accepted filters also fit corpus (4) and vocabulary (6) statements. Host coordinator and
  worker theme entry points validate scopes before capability calls, cache lookup, labelling or
  empty-scope returns; remote labelling validates before concept embedding. Boundary regressions
  cover export → close → filter reload, slow export → mode round trip, the 32,765-bind edge,
  `InvalidRequest`, and no labelling/analysis side effects. Optional mock scalar/date coercion and
  mixed-range interpretation changes were left unchanged.
- Phase B host validation follow-up (2026-12-24, uncommitted): draft DTO mapping now validates the
  complete facet list before authorization, and authorized execution validates both plan facets and
  every plan-plus-partition combination before release checks, cancellation/registration, empty-scope
  returns, or retrieval dispatch. Regressions cover 33 individually valid DTO predicates and 32 plan
  facets plus one partition facet with an empty authorized scope. Backend export-write cancellation
  remains outside the UI-stale-completion fix; the current client has no abort signal.
- Phase B final verification (2026-12-24, uncommitted): scoped worker facet/retrieval/theme tests =
  93 passed; application semantic indexing = 38 passed/1 skipped; full `fm-knowledge` = 321 passed;
  scoped semantic frontend = 281 passed. Full workspace nextest = 5,907 passed/34 skipped; all
  workspace doctests passed. Full frontend = 407 files/4,841 passed; scripts = 250 passed/3 skipped;
  frontend typecheck, `pnpm run lint` and `git diff --check` passed. One repeated full-frontend run
  hit the known theme-registry timeout; its isolated 9 tests and the final full rerun passed. Status
  remains open pending Windows/Linux and post-commit `api:check`; no commit or push was made.
- Phase B latest review blocker fixes (2026-12-24, uncommitted): added negotiated
  `StructuredFacetFilters` capability and fail-closed gates for request-level and partition
  knowledge facets and every legacy/typed theme operation; preserved remote semantic
  `InvalidRequest` through a dedicated corpus-theme capability error; added shared mock DTO,
  range/date, list and strictest SQLite-budget validation at planning, execution and projections;
  and cleared cluster responses at reload start while binding export to the current response,
  generation and fingerprint. Regressions cover old workers, malformed legacy IPC requests,
  invalid mock filters and a queued export during a pending filter reload. Verification: scoped
  Rust = 643 passed/1 skipped; scoped frontend = 371 passed; full frontend = 408 files/4,864
  passed; filtered full workspace = 5,910 passed/35 skipped; doctests passed; scripts = 250
  passed/3 skipped; `pnpm run lint` and `git diff --check` passed. The unfiltered workspace run
  still has the unrelated `fm-archive::containers::a_dmg_is_browsed_through_a_read_only_attach_and_detached_again`
  300-second timeout (5,910 passed/34 skipped in that run). Windows/Linux and post-commit
  `api:check` remain open. Status remains open; no commit or push was made.
- Phase B final review blocker fixes (2026-12-24, uncommitted): filtered vocabulary analysis now
  preflights the original facet-filtered scope before global labelling/embedding, so old workers
  reject it before any labelling RPC. Cluster source lookups are bound to the current generation,
  response/fingerprint, scope, mode and filters, with stale success/error callbacks suppressed;
  vocabulary results, maps and selections are cleared at analysis start and queued concept searches
  are guarded. Mock facet maps use null prototypes and own-property lookups, and legacy
  include-only/exclude-only JSON now defaults and round-trips. Regressions cover all three blockers
  and the serde compatibility case. Verification: scoped Rust = 27 passed (12 corpus-theme + 15
  facet-filter); scoped frontend = 51 passed; full workspace nextest = 5,913 passed/34 skipped and
  all doctests passed; full frontend = 408 files/4,868 passed; TypeScript, `pnpm run lint` and
  `git diff --check` passed. Status remains open pending Windows/Linux and post-commit `api:check`;
  no commit or push was made.
- Phase B final approval (2026-12-24): independent review approved the shared 30-chunk mock
  population and largest-first theme projection with deterministic ID ties. Final verification:
  full frontend = 408 files/4,869 passed; scoped mock/facet/integration tests = 82 passed;
  `pnpm run lint`, frontend typecheck and `git diff --check` passed. Earlier final Rust verification
  = 5,913 passed/34 skipped with doctests. Marked done after approval; Windows/Linux and the
  post-commit `pnpm api:check` remain explicitly unrun and must be checked after commit.
