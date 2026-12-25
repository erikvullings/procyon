# Indexing a JSONL feed and finding your own themes in it

Worked example: a large JSONL file with one scraped YouTube transcript per line, searched for the
themes of a Dutch SKOS vocabulary. Tasks 0455 (JSONL) and 0456 (vocabulary themes).

## 1. Add the JSONL file to the semantic index

1. Right-click the `.jsonl` / `.ndjson` file → **Add to semantic index…** (also under Tools). Only
   that file is enrolled; its folder and siblings are not.
2. The dialog samples the first records and lists every key (nested keys as dotted paths such as
   `channel.title`, sorted by name) with its type, how often it occurs and an example value. Procyon
   pre-selects a guess. Give each key one role: **Title**, **Body** (several allowed, joined in
   order), **Source**, **Reference** (URL or id), **Date**, **Extra** (kept as `key: value` lines) or
   **Ignore**. Unmapped keys are never indexed.
3. Confirm. The mapping is stored on the enrolled file and survives restarts; **changing it
   re-indexes the file**. Every line stays its own document (own provenance: the line number), and
   title/source/reference travel with the passage, not in the text that is embedded.

For `raw_yt_articles_no_logos.jsonl` a good mapping is: Title `title`, Body `text` (optionally
`summary`), Source `channel.title`, Reference `url`, Date `pub_date`, Extra `language`.

Limits: the dialog samples the first 4 MiB (≤200 records, ≤200 keys, depth 3). A file that already
sits inside an enrolled recursive folder is not special-cased.

## 2. Your own SKOS vocabulary

`docs/examples/subversieve-themas-nl.skos.json` is a Dutch example (39 concepts, 8 top themes:
complotdenken, wantrouwen tegen de overheid, extreemrechts gedachtegoed, geweld en opruiing,
religieus extremisme, radicaal activisme, desinformatie, radicalisering) with Dutch labels,
alternative labels and definitions. It is an illustrative starting point for benchmarking, **not** an
authoritative or validated classification; review and extend it for real casework.

1. **Settings → Semantic → Concept vocabularies** → import the JSON (`procyon-skos-1`; RDF must be
   converted first).
2. Attach it to the enrolled file (or folder) so the labelling phase annotates its chunks. Wait until
   indexing and labelling finish.
3. Open **Themes → By vocabulary**, pick the vocabulary.

Each concept shows the distinct documents and passages that carry it (narrower concepts rolled up, a
chunk counted once even when several narrower concepts match), a share bar, the best-matching
documents with an excerpt and line number, and **Search within this concept**, which opens a Knowledge
Search limited to the strongest matching documents. Concepts without matches stay listed ("no
match"), so absence of a theme is visible too.

### Examples, negative examples, and lexical labels

Concepts in the `procyon-skos-1` JSON may also contain optional example and label fields. Import and
export preserve them:

- `example` maps to `skos:example`. Each passage is embedded separately as positive example evidence;
  a chunk can match through its closest label, definition, or example rather than an averaged vector.
- `procyonNegativeExample` is Procyon's negative-example extension. Each passage is embedded as a
  negative example. If its best cosine is strictly greater than the chunk's best positive cosine for
  that concept, the chunk does not match the concept.
- `hiddenLabel` and `exactAltLabels` are matched lexically and are **not embedded**. `altLabels` still
  accepts strings for vector evidence; an entry such as `{ "text": "elitecomplot", "exact": true }`
  is normalized into `exactAltLabels` on import. Matching streams the authorized complete chunk text
  and uses exact normalized literal matches (confidence 1.0) or accent-folded matches (confidence
  0.9), with grapheme-aware word boundaries. There is no fuzzy/edit-distance matching. Emoji,
  keycap, ZWJ and tag sequences and coded terms such as `C++` are preserved.

For example:

```json
{
  "uri": "https://example.test/concepts/institutional-distrust",
  "prefLabels": { "nl": "Institutionele wantrouwen" },
  "altLabels": { "nl": [{ "text": "elitecomplot", "exact": true }] },
  "example": ["De overheid lost deze kwestie niet op."],
  "procyonNegativeExample": ["De gemeente repareert het fietspad dit weekend."],
  "hiddenLabel": ["geheime elite"]
}
```

The vocabulary-level `labellingConfig` is available in **Settings → Semantic → Concept vocabularies →
Advanced labelling**. It uses camelCase on the SKOS wire and accepts these bounded fields:
`spreadFactor` (0–100), `minScore` (0–1), and `maxConceptsPerChunk` (1–32). Legacy snake_case config
is accepted when reading older stores/RPC payloads. The legacy `lexicalFuzzyDistance` field is still
accepted for wire compatibility but is ignored; lexical matching is exact/accent-folded only. Vector
and lexical evidence are fused per chunk, and each stored annotation records its evidence kind, best
label, score, and threshold.

Per-concept `spreadFactor` overrides are deferred to Phase D's evaluation/default-switch work; this
phase implements the vocabulary-level configuration only and does not silently apply a per-concept
value.

Notes: labelling is an embedding or lexical match, so matches are *related to* a concept, not a
verdict. Per-concept lists are bounded (5 passages, 100 sources); the concept counts are exact. The
view reads stored annotations, so it is fast and recomputes nothing; if it says the vocabulary has
labelled nothing, the vocabulary is not attached or labelling has not finished.
