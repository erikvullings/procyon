# 0481 Analysis views: timeline, sources, reach and co-occurrence

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
