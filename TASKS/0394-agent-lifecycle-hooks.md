# 0394 Agent lifecycle hooks

Status: open
Priority: medium
Subsystem: backend, agent, plugins
Depends on: 0391

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0390. There are no extension points around the loop: no before/after tool call,
on prompt submit, or on turn end. Hooks are also the natural way for Lua plugins to observe or
veto agent actions.

## Acceptance Criteria
- Hook points in `run_turn`: before-tool (may deny/modify args), after-tool (may annotate result), on-user-prompt, on-turn-end
- Hooks registered by hosts and by Lua plugins (bounded time, failures isolated and reported)
- Hook decisions appear as step lines the person can see

## Implementation Notes
- Pairs with 0387 (plugin tools).

## Agent Notes
- Created from the 2026-12-05 review; not started.
