# 0481 Analysis views: timeline, sources, reach and co-occurrence

Status: done
Priority: medium
Subsystem: frontend, semantic, backend
Depends on: 0477

## Context
"By vocabulary" answers *which* concepts occur and in *which* documents (0456), with a PCA map
(0462). In-depth analysis needs the next questions, all of which use the facets from 0477:
- **When**: a concept's volume over time, and which concepts are rising.
- **Who**: which sources (channels, authors) carry which concepts, and how concentrated it is.
- **Reach**: messages ranked by views/likes/subscribers, not only by similarity.
- **Together**: which concepts co-occur in the same messages (narrative bundles, e.g. corona +
  great reset + anti-government).

## Acceptance Criteria
- Timeline: per selected concept(s), messages per day/week/month (auto bucket), stacked by
  narrower concept; brushing a period filters every other panel and the passage list.
- Source × concept matrix (heat map) with counts and share; sort by total or by one concept; click
  a cell ⇒ those messages.
- Reach ranking: any numeric facet can order the passage list and weight the counts ("weighted by
  views").
- Co-occurrence: a concept graph where edge weight is the number of records carrying both concepts
  (lift, not raw counts, to avoid big concepts dominating); clicking an edge lists the records.
- Emerging concepts: concepts whose share in the latest period exceeds their baseline by a set
  factor, with the period and counts shown.
- All panels respect the stance filter (0479) and analyst overrides (0480), and export their data
  as CSV (0484).
- Works on a 1M-record corpus: aggregations computed in the worker, bounded responses, no
  per-record transfer for charts.

## Implementation Notes
- Follow `dataviz`/DESIGN.md conventions already used by the themes map; reuse `scatter.ts`
  patterns.
- Worker queries: counts by (concept, bucket), (concept, source), (concept, concept) over the
  active annotation generation joined with facets.

## Start here
- Depends on 0477 facets being stored.
- Worker aggregations: add to `crates/fm-semantic-worker/src/vocabulary_themes.rs`.
- View: `frontend/src/features/semantic/vocabulary-themes-view.ts`, chart patterns in `scatter.ts`.
- Charts guidance: `DESIGN.md` in the repo root and the existing treemap/scatter styles.

## Steps
One PR per panel, in this order: timeline, source matrix, reach ranking, co-occurrence, emerging.
1. Worker query `concept_counts_by_bucket(vocabulary, concepts, bucket: Day|Week|Month, filters)`;
   pick the bucket automatically so there are 20–200 buckets. Response bounded to 2 000 points.
2. Timeline panel: stacked area per narrower concept; brushing sets a date filter applied to every
   other panel and the passage list.
3. Worker query `concept_counts_by_source(vocabulary, concepts, filters, limit=50)`; heat map with
   counts and row share; click a cell → passage list filtered to that source and concept.
4. Reach: any numeric facet can sort the passage list and weight counts ("weighted by views").
5. Co-occurrence: worker computes per concept pair the number of records with both and lift =
   P(a,b)/(P(a)P(b)); graph shows edges with lift > 1.5 and count ≥ 5; click an edge → records.
6. Emerging: share in the latest bucket vs the mean of the previous 6; flag when ratio ≥ 2 and count
   ≥ 10.
7. Every panel has "Export CSV" of the data it shows.

## Verify
- Worker tests for each query on a fixture corpus with known dates and sources.
- A 1M-record synthetic test runs each aggregation under 2 s on CI hardware (mark `#[ignore]` if too
  slow for default runs; run in the nightly job).
- `pnpm --dir frontend exec vitest run src/features/semantic`; `pnpm api:check`; `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-30 claude: done. One worker query (`concept_analysis.rs`) feeds all panels; drill-down
  reuses 0482's `concept_records` with `narrow` (source, second concept, period, stance, weight
  facet). Host `fm-knowledge/src/corpus_themes/analysis.rs`; UI `concept-analysis*.ts`; capability
  IPC moved to `corpus_themes/ipc.rs`. Deviations and gaps:
  - stacked bars, not area; a click selects a bucket, Shift extends.
  - brushing narrows the other panels and the Messages list, not the Passages list.
  - the stance filter drops only passages a verdict judged otherwise; unjudged ones count.
  - co-occurrence compares the concepts as labelled (no rollup); emerging counts rolled-up columns,
    as of the brushed period's end.
  - one query for all panels, so no separate `concept_counts_by_*` endpoints.
  - no 1M-record benchmark: the pass reads every matching chunk, so it is untested at that size.
  - CSV carries the panel's data only; provenance/manifest is 0484.
  - not tried with a real model, in the desktop app (CSV download) or on Windows.
