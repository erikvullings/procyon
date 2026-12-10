# 0433 Photo tags and caption reuse from embeddings

Status: open
Priority: medium
Subsystem: backend, frontend, semantic
Depends on: 0425, 0426

## Context
Captions from a vision model (0426) take seconds per photo; a library of tens of thousands of
photos takes days. The EmbeddingGemma 2 photo vectors (0425) are already there and support two
cheap passes, so fewer photos need a model call:
- **Tags by comparison.** Embed a list of labels once ("beach", "birthday", "snow", "dog", "meme
  with text", "screenshot", "receipt", …) and compare each photo vector with them. This is a dot
  product per label (microseconds per photo) and gives tags and scene types, not a sentence.
- **Caption reuse for near-duplicates.** Bursts and series contain many near-identical photos. A
  photo whose nearest neighbour in the `photos` collection is above a similarity threshold and
  already has a description (XMP or generated) gets that description, marked as reused, instead
  of a model call.

An embedding cannot be turned back into text (there is no decoder), so this does not replace 0426.
It reduces how many photos 0426 has to caption.

## Acceptance Criteria
- **Label vocabulary.** A versioned, data-driven list of labels with optional groups (scene,
  object, event, document type, "messaging/meme"), embedded once per library/model and cached. The
  person can add their own labels. The labels are localised for display; the text embedded stays
  in one language (English), unless measuring shows another works better.
- **Tag stage** on the 0425 pipeline (Gemma libraries only; `Unavailable` with the existing reason
  on E5): stores tags whose score is above a per-label threshold, with source `generated` and
  method `zero-shot` plus the score. Never adds a tag that exists from XMP, and never replaces XMP
  tags. Runs after the image-embedding stage without reading the photo again.
- **Caption reuse stage** before captions (0426): for a photo without a description, query the
  nearest neighbours (Zvec); if the best neighbour with a description is above the
  near-duplicate threshold and within a configurable time window (same burst/day), copy its
  description with source `generated`, method `reused` and the source photo. The caption stage
  then skips that photo. A reused caption can be replaced by a real one on request, per photo or
  per selection.
- **Prioritisation in 0426** uses the passes: photos that are not near-duplicates and are
  favourites, opened or searched for go first; "caption the rest" remains available.
- **Measured thresholds.** On a sample set: precision/recall of zero-shot tags per label group,
  and the share of near-duplicate reuse that a person would accept. Record the thresholds and
  numbers in Agent Notes. Defaults stay conservative (high thresholds) until measured.
- UI: tags show their method and score on hover; reused captions show "from a similar photo" with
  a link to it; the label list is editable in Settings. HTTP, Tauri and mock parity; strings in all
  8 locales.
- Tests: tag stage with a fake vector backend (labels scored deterministically), XMP tags kept;
  reuse with interleaved bursts (several bursts, unsorted dates, one photo with an XMP
  description); reused captions never chain from another reused caption; E5 library unavailable.
  Lint, Rust and frontend tests pass; `pnpm api:check` clean.

## Implementation Notes
- Text embeddings of the labels and photo vectors share EmbeddingGemma 2's space; label vectors
  come from the existing text-embedding path through the worker (opaque ids, no paths).
- 0431 (photo source filter) can use the "messaging/meme" and "screenshot" label scores as its
  optional content signal.
- Keep scoring and threshold logic pure (no I/O), so it can be tested and later tuned offline.

## Agent Notes
- 2026-12-10 claude: drafted at the user's request (can embeddings produce captions? Not
  directly; tags and reuse of captions from near-duplicates instead).
