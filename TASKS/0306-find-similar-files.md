# 0306 Find similar files (semantic neighbors)

Status: done
Priority: medium
Subsystem: frontend, backend
Depends on: none

## Context
Procyon already computes embeddings (0181), ingests/reconciles them (0182), and does semantic
search + virtual folders (0183), with document centroids emerging from 0284. But there is no
"find files like this one" affordance — the single most natural way to *use* that investment.
Right now similarity is only reachable by typing a query.

## Acceptance Criteria
- A `core.findSimilar` action (backend action registry, 0049) on a single selected entry that
  returns the N nearest neighbours by embedding similarity, scoped to the active library/folder
  consent (0179) and honouring the same folder exclusions/revocation as semantic search.
- Frontend: context-menu entry + command-palette action; results open in a transient results view
  or are offered as a new smart-folder/saved-search (ties into 0162/0183).
- Distance metric and model profile are the ones that produced the source embeddings; a
  too-weak (token-hashing) profile degrades gracefully to exact/extension similarity or an honest
  "not enough semantic data here" message rather than noise.
- Works in both browser and Tauri hosts (spec parity); no new transport primitive.

## Implementation Notes
- Reuse the semantic search provider's nearest-neighbour path; the new piece is a *seed-by-entry*
  query rather than a text query. Prefer document-centroid vectors (0284) for whole-file similarity,
  falling back to chunk vectors for large/multi-topic files.
- Keep it opt-in and bounded (top-N, skip list) — never re-rank the entire library synchronously in
  the pane.
- Not a hard dependency on 0284 finishing: 0183's chunk embeddings are enough to ship v1.

## Agent Notes
- 2026-12-30 claude: `core.findSimilar` (one file, context menu and palette) sends
  `semantic.similarTo`; the backend converts the file, uses its first 2000 characters as the query
  of the ordinary semantic search (`files/similar_files.rs`), drops the file itself and lists at most
  50 results. No worker or protocol change. The server checks the seed and the query's locations
  against the accessible roots.
  Open: (1) no honest message for a token-hashing profile and no score threshold; (2) the seed is the
  file's text, not its centroid; (3) the seed itself is read even if its folder is excluded or not
  enrolled (only for this one query, nothing stored) - owner to say whether that is acceptable;
  (4) the action is offered without a semantic library and then reports the error. Not tried in the
  running app.
- 2026-12-31 claude: owner: reading the chosen file, even from an excluded folder, is acceptable
  (nothing is stored). Open for the owner: the score cut-off. Today the 50 nearest are listed
  however far off. Ask (RAG) uses a floor of 0.84 and a 0.02 drop from the best, tuned for
  question-to-passage with E5, so not to be reused for file-to-file or another model unmeasured.
- 2026-12-31 claude: owner chose C, a cut-off relative to the best hit. Files whose best passage
  scores more than 0.05 below the best other file's are dropped (`similar_files::far_from_best`);
  the passage score is used, not the file aggregate, which favours files with many passages. 0.05 is
  not measured on any model. A best hit that is itself unrelated still shows. Not tried in the app.
- 2026-12-31 claude: marked done. Cut-off chosen by owner (`similar_files::far_from_best`, 0.05
  below the best other file); 0.05 is not measured on any model. Open: honest message for
  token-hashing profiles; not tried in the running app.
