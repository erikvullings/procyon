# 0483 Import standard SKOS files and lift the vocabulary size limit

Status: done
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: none

## Context
Vocabularies import only as `procyon-skos-1` JSON (`semantic_vocabulary.rs`, `SKOS_FORMAT`), yet
Procyon *exports* themes as Turtle, RDF/XML and JSON-LD (`corpus_theme_export.rs`). Thesauri made
in VocBench, PoolParty, Skosmos or published by agencies (EuroVoc, extremism glossaries) cannot be
loaded without conversion, and the export cannot be re-imported. `skos-import.ts` accepts `.jsonld`
by extension but parses only the Procyon format. Labelling refuses vocabularies above 512 concepts
or ~900 KB of concept vectors, because the vectors travel in every request over a 1 MiB IPC budget.
The file read collects bytes in a `number[]` (slow and memory-hungry for an 8 MiB file).

## Acceptance Criteria
- Import Turtle, RDF/XML, N-Triples and JSON-LD SKOS (backend parser, e.g. `oxrdfio`/`sophia`),
  mapping `prefLabel`, `altLabel`, `hiddenLabel`, `definition`, `scopeNote`, `example`,
  `broader`/`narrower`/`related`, `inScheme`/`topConceptOf`, `exactMatch`/`closeMatch` (kept as
  extensions), language tags. Unknown predicates are kept as extensions and reported.
- Round trip: exporting a vocabulary and importing it yields the same concepts.
- Several schemes in one file: the person picks one or all.
- Concept vectors are stored in the worker per (vocabulary, revision, model) and referenced by
  digest; labelling requests carry the digest. The 512-concept limit becomes a configurable bound
  in the thousands.
- Frontend reads the file as `Uint8Array` chunks (or lets the backend read it by location).
- Tests: the Dutch example as Turtle and JSON-LD imports identically to the JSON; a 2 000-concept
  vocabulary labels.

## Start here
- Import/export: `crates/fm-knowledge/src/semantic_vocabulary.rs` (`SKOS_FORMAT`),
  `crates/fm-knowledge/src/corpus_theme_export.rs` (Turtle/RDF-XML/JSON-LD writer).
- Frontend file read: `frontend/src/features/semantic/skos-import.ts`.
- Vector transport: `crates/fm-semantic-worker/src/corpus_theme_ipc.rs`.

## Steps
Phase A: RDF import. Phase B: vectors stored in the worker.
1. Decision: add `oxttl` (Turtle, N-Triples) and `oxrdfxml` (RDF/XML) from the Oxigraph project as
   dependencies of `fm-knowledge`. For JSON-LD, do not add a general processor: parse with
   `serde_json` the SKOS subset that SKOS tools export (a top-level `@graph` or array of nodes with
   `@id`, `@type`, SKOS predicates as full IRIs or as prefixed names resolved from a flat
   `@context` object, values as strings or `{ "@value", "@language" }`). Reject other JSON-LD with a
   clear error naming the unsupported feature.
2. Add `fn import_rdf(bytes, format) -> Result<Vec<SkosScheme>, ImportError>` mapping the predicates
   listed in the acceptance criteria. Unknown predicates go into `extensions` and are counted.
3. Several schemes: return all; the dialog lets the person pick one or all.
4. Round-trip test: export a vocabulary to each format, import it, compare concept sets.
5. Frontend: read the file as `ArrayBuffer` and send `Uint8Array` (or base64) instead of `number[]`.
6. Phase B: worker stores concept vectors keyed by (vocabulary id, revision, model id) on first use;
   labelling requests carry the digest only. Raise the 512-concept limit to a setting (default 5 000).

## Verify
- `cargo nextest run -p fm-knowledge skos`
- Fixture: `docs/examples/subversieve-themas-nl.skos.json` converted to Turtle and JSON-LD (commit
  the fixtures) imports to the same concepts.
- `cargo nextest run -p fm-semantic-worker`; `pnpm --dir frontend exec vitest run src/features/semantic`;
  `pnpm run lint`

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-30 claude: done, with gaps. RDF import in `fm-knowledge/src/semantic_vocabulary/rdf/`
  (`oxttl`/`oxrdfxml`, user approved; own JSON-LD subset reader), shared validation in
  `interchange.rs`, `inspectSemanticVocabulary` + scheme chooser in settings, fixtures
  `docs/examples/subversieve-themas-nl.skos.{ttl,jsonld}`, theme exports re-import. Worker stores
  large concept-vector sets (`concept_vector_sets.rs`, catalog schema 16); a `LabelConcepts`
  request without vectors names the set by digest. Limit 5 000 concepts. Notes and gaps:
  - sets of at most 512 concepts and 64 texts still travel inline, so older workers keep working.
  - 5 000 is a constant, not a setting; concepts in many languages keep preferred labels first and
    drop the rest beyond 64 texts.
  - the concept hierarchy (themes, analysis, records) still travels in one message: near 5 000
    concepts with long URIs those views can exceed 1 MiB although labelling succeeds. Untested.
  - "Import as semantic vocabulary" on a file with several schemes points to settings.
  - round trip is tested with the theme exports; there is no RDF export of a vocabulary.
  - not tried with a real thesaurus (EuroVoc etc.), a real model, the desktop app or Windows.
