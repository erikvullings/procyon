# 0479 Promotes, reports or refutes: verify concept hits with a model

Status: open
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

## Agent Notes
- 2026-12-19 claude: drafted from the JSONL/SKOS review. Biggest single gain for the stated use.
