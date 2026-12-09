# 0427 Faces, clusters and the people UI

Status: open
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: 0424, 0425

## Context
Child (d) of 0422. A vision LLM cannot know who people are; asked, it invents names. Naming needs a
separate face pipeline: detect faces, embed them, cluster them, and let the person label clusters.
Face embeddings are biometric data and stay local. Names imported from XMP (MWG face regions,
0425) are labelled seeds: they name their cluster and propagate to unnamed faces.

## Acceptance Criteria
- **Stage 2: face detection + embedding + clustering**, optional and separately resumable. Input is
  the reduced image from 0424, in memory.
- **XMP names as seeds.** Regions already named by an XMP import skip naming but are still detected
  and embedded, so they join clusters and label them; names propagate to unnamed faces of the
  same cluster as suggestions. Imported names are never overwritten.
- **Local index.** Face boxes, cluster ids and names are stored under the semantic-data root with
  the existing consent rules; excluding a folder removes its faces and embeddings.
- **People UI.** List face clusters with sample crops; name, merge, split and reject clusters;
  names apply to all members. Naming is never automatic.
- **Search.** "Photos with Anna" through face labels, via the existing knowledge search.
- **Budgets.** Bounded concurrency and bytes per photo; progress counts photos.
- **Hosts.** Cluster list, edit commands and crops exposed by HTTP, Tauri and mock (spec rule 9);
  generated code regenerated, `pnpm api:check` clean.
- Tests: fake Graph server, temp roots, frontend tests for the people UI; `pnpm run lint` passes.

## Implementation Notes
- Detector/embedder are optional managed components in `fm-semantic-components`; the licence must
  allow local, non-commercial use at minimum and is recorded. No default before measuring.
- Crops are cut from the reduced image; do not fetch originals.

## Agent Notes
- 2026-12-09 claude: split from 0422.
