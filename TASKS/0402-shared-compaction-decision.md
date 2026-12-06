# 0402 Compaction decision and outcome shared by chat and terminal

Status: done
Priority: low
Subsystem: backend, agent
Depends on: 0353, 0359, 0398

## Context
Issue 2 of the 2026-12-06 architecture review. Chat (`chat.rs`) and terminal (`terminal_assist/mod.rs`)
each repeated the same decision around `fm_agent::compact_when`: "is a compaction due", the
progress event, mapping an `Err` to a fallback step, and the same two user-facing strings.

## Acceptance Criteria
- `fm-agent` owns the decision and outcome (`compaction_due`, `compact_history`,
  `CompactionOutcome`) and the two strings (`COMPACTION_PROGRESS`, `COMPACTION_FAILED`)
- Both hosts keep only their storage mapping and events
- A compaction rule change is made once

## Agent Notes
- The review rated this "worth exploring" because the storages differ (saved exchanges with an
  origin mapping vs steerable session messages). That held: the history rendering
  (`history_messages`, `past_exchange`, `build_prompts`) stays in chat, since it exists to map a
  cut back to a saved message, and the terminal stores the summary note in place. Only the
  decision, outcome and wording are shared.
- Cancellation is not part of the outcome: chat tells a cancelled request from a failure with
  its own token.
- `compact_when` and `compact` are unchanged; `compact_history` wraps them.
