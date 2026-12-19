# 0483 Import standard SKOS files and lift the vocabulary size limit

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review.
