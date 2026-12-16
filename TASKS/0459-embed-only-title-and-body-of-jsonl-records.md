# 0459 Embed only the title and body of JSONL records

Status: done
Priority: medium
Subsystem: semantic
Depends on: 0455

## Context
Every JSONL chunk was embedded as `<url> (or channel · date) > <title>` + body: the embedding prefix
keeps the *innermost* section elements, and 0455 put title, "channel · date" and URL in the
section path. On a 586 MB YouTube-transcript file the themes came out as "weltschmerz, cafe,
youtube" and "jorn, luka, youtube": the clustering sorted by channel and URL, not by topic.

## Acceptance Criteria
- A JSONL record embeds its title and body only. Channel, date and URL stay in the section path
  (display, citation) but are not in `Chunk::embedding_input`.
- Existing JSONL windows re-embed once; no other format re-embeds.

## Implementation Notes
- `StructuralUnit::embedded_section_depth: Option<usize>`: how many leading section-path elements
  go into the embedding input (`None` = all, every other format). The chunker budgets and builds
  `embedding_input` from `embedded_section_path(unit)`, and keeps the full path for display.
- JSONL sets it to 1 with a title, 0 without.
- `JSONL_EMBEDDING_LAYOUT_VERSION` joins the worker's ingestion signature of JSONL windows only
  (`ingest_signature` in `ingestion.rs`), so bumping it re-embeds JSONL and nothing else. The
  structural chunker version is deliberately unchanged: it would re-embed every library.

## Agent Notes
- Done. Tests: `only_the_title_and_body_are_embedded_*`, `a_record_without_a_title_embeds_only_its_body`
  (`formats/jsonl.rs`), `chunks_cite_the_record_line_and_exclude_metadata_*` (`tests/jsonl_conversion.rs`).
- After upgrading, the next scan re-embeds the ~140 windows (~315k chunks). Existing k-means theme
  runs go stale and must be analysed again.
- Side effect, not measured: the channel name no longer contributes to a chunk's vector, so a
  query naming only a channel matches less well by similarity than before.
