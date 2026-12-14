# 0457 Keep JSONL fields for display without indexing them

Status: done
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: 0455

## Context
0455 drops every key without a role. A feed record has values (channel name, view counts, summary) worth
seeing next to a passage in Themes and Knowledge Search that should not be embedded.

## Acceptance Criteria
- New dialog role "Keep (not indexed)"; stored in the root's mapping (`keep`), part of the source
  fingerprint (changing it re-indexes).
- The converter reads kept keys per record; values never enter the indexed text or section path.
- Kept values appear beside the passage in the Themes view and Knowledge Search.
- Bounded: 300 chars per value, 2000 per record.

## Implementation Notes
- Carrier is `Provenance::JsonlRecord.retained` (serde default, omitted when empty): provenance
  already reaches every passage/hit DTO, so no catalog schema or protobuf change. Each chunk of a
  record repeats its retained values (<= 2 KB).
- Scalars and lists of scalars only; nested objects, opaque blobs and missing keys are skipped.
- Frontend: `retained-fields.ts` parses provenance; `retained-fields-view.ts` renders a `dl`.

## Agent Notes
- 2026-12-14 claude: done. Not verified against the real 585 MB file; existing indexed files must be
  re-indexed (change the mapping, or remove and re-add) to gain retained values. Possible follow-up:
  suggest `keep` keys by default (numeric counts), per-document view with all kept values once.
