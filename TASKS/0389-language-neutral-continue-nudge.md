# 0389 Language-neutral continue nudge

Status: open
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
