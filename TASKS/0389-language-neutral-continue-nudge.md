# 0389 Language-neutral continue nudge

Status: done
Priority: low
Subsystem: backend, agent
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0383. `announces_more_work` (`crates/fm-agent/src/turn.rs` ~217) matches nine
English phrases in the reply tail; the UI ships 8 languages, so models answering in other
languages are never nudged unless a host supplies its own `ContinueNudge`.

## Acceptance Criteria
- Nudge detection works for the app's UI languages (phrase lists per locale, or a structural signal such as a reply ending with an unfinished plan / no final answer marker)
- Tests for at least en, nl, de

## Implementation Notes
- None yet.

## Agent Notes
- Created from the 2026-12-05 review; not started.
- 2026-12-05: Done. `announces_more_work` (`crates/fm-agent/src/turn.rs`) now checks the last
  240 chars against `PROMISES`: first-person continuation phrases for all UI languages (en, nl,
  de, fr, es, it, pl, pt), curly apostrophes normalised. A reply ending in `:` (or full-width
  `：`) counts in any language. Still only applied after the model used a tool in the turn, so a
  plain answer is never nudged. Phrases are deliberately multi-word ("ik ga nu", not "ik ga") to
  avoid false hits like "Ik ga ervan uit"; tests `promises_are_found_in_the_ui_languages` and
  `finished_answers_are_not_promises` in `turn/tests.rs`. New UI language → add its phrases.
