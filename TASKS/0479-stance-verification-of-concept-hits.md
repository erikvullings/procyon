# 0479 Promotes, reports or refutes: verify concept hits with a model

Status: done
Priority: high
Subsystem: backend, semantic, agent, frontend
Depends on: 0478

## Context
Embedding similarity finds passages *about* a theme. For "find messages that undermine society"
that is not enough: a news report on the Great Reset conspiracy, a fact-check debunking it and a
video spreading it all score alike. The investigator wants the messages that *promote* or
*endorse* the narrative, and wants to see the others separately. Only reading the passage against
the concept's definition can tell them apart. Procyon already has local and hosted LLM profiles
(roles, consent) and a structured-output turn (`run_structured_turn`).

## Acceptance Criteria
- An optional second stage, per vocabulary, run on the top-N candidate chunks per concept (N
  bounded, setting): a model reads the passage, the record title and the concept's definition and
  scope note, and returns structured JSON: `stance` (`promotes`, `neutral_report`, `refutes`,
  `unrelated`), `confidence`, a one-sentence `rationale` quoting the passage, and optionally the
  `target` (group or institution the message is directed against).
- Results are stored as attributes of the annotation, versioned by model, prompt digest and concept
  revision; re-verification only for changed inputs.
- Views filter by stance (default: promotes); counts show the split per concept. `unrelated`
  verdicts lower that concept's precision estimate (0480).
- Runs as a background job with progress and cancel, under the LLM role's consent; nothing runs
  without a configured role. With a local model no passage text leaves the device; with a hosted
  model the person is told once per vocabulary which provider receives passages.
- The UI words this as an aid to review, not a finding: every verdict shows its rationale and the
  passage, and can be overruled (0480).
- Tests with a fake model: stance stored and filtered; a changed definition re-verifies only that
  concept; cancel leaves earlier verdicts intact.

## Start here
- Candidate hits: `crates/fm-semantic-worker/src/vocabulary_labelling.rs`, annotations in
  `crates/fm-semantic-worker/src/semantic_storage.rs` (`ConceptAnnotation`,
  `publish_concept_annotations` ~1858).
- LLM access from the knowledge layer: the `KnowledgeLlm` trait in
  `crates/fm-knowledge/src/llm_gateway.rs`.
- Structured output: `run_structured_turn` in `crates/fm-agent/src/turn.rs`.
- Jobs and progress: how summaries run as jobs in `crates/fm-knowledge/src/` (follow the same
  pattern).
- View: `frontend/src/features/semantic/vocabulary-themes-view.ts`.

## Steps
1. Define the result type in `crates/fm-knowledge/src/stance.rs`: `pub enum Stance { Promotes,
   NeutralReport, Refutes, Unrelated }` and `pub struct StanceVerdict { stance, confidence: f32,
   rationale: String, target: Option<String>, model: String, prompt_digest: String,
   concept_revision: String }`.
2. Write the prompt as a `const` with placeholders for record title, passage, concept pref label,
   definition and scope note. Require JSON matching the struct; reject anything else and retry once.
3. Add storage: `stance_verdicts(annotation_key, …)` next to annotations; key = (vocabulary, concept,
   chunk content hash). A verdict is reused while model, prompt digest and concept revision match.
4. Add a background job `VerifyConceptHits { vocabulary, concepts, top_n }` (default `top_n` 50 per
   concept) with progress, cancel and resume (skips existing verdicts). It refuses to start without a
   configured LLM role and consent.
5. Before the first run with a hosted provider, show a one-time notice per vocabulary naming the
   provider that receives passages.
6. View: a stance filter (default "promotes"), the counts per stance per concept, and per passage the
   stance chip with the rationale on hover. An "overrule" control writes an analyst decision (0480).
7. Add the UI text "This is a reading aid, not a finding" in the panel header.

## Verify
- Tests with a fake `KnowledgeLlm`: verdict stored and filtered; changed definition re-verifies only
  that concept; cancel keeps earlier verdicts; malformed JSON retried once then marked failed.
- `cargo nextest run -p fm-knowledge stance`
- `cargo nextest run -p fm-semantic-worker`
- `pnpm api:check`; `pnpm --dir frontend exec vitest run src/features/semantic`; `pnpm run lint`

## Decisions
- `top_n` is per concept, not global. Verdicts never change concept matching by themselves; they only
  filter views and feed 0480's precision estimate.

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review. Biggest single gain for the stated use.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-30 (Claude): implemented. `fm-knowledge/src/stance.rs` (prompt, verdict store
  `semantic-stance-verdicts.json` beside the vocabularies, one cancellable job),
  `corpus_themes/stance.rs` (candidates, passage join, review-sample precision),
  `service/stance.rs`, `/api/v1/semantic/stance/*` plus Tauri parity, `features/semantic/stance.ts`.
  Deviations from the steps: verdicts live in the knowledge layer, not the worker (no new worker
  protocol; a verdict is only shown next to a passage the caller may read); candidates are the best
  passage per document per concept (max 50, worker cap raised 20→50 with fallback for older
  workers); the overrule control stores the person's stance in the verdict store (Confirm/Reject
  keep their 0480 meaning); the model reads the passage excerpt (≤4,096 chars), not through
  `run_structured_turn`. Reviewed once; all nine findings fixed. Not tried with a real model.
  Limit: excluding a folder does not delete its stored rationales (they are never shown).
