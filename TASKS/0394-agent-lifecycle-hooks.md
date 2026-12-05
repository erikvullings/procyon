# 0394 Agent lifecycle hooks

Status: done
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
- Done. `fm-agent/src/hooks.rs`: `Hook` trait (`before_tool` -> Proceed/Deny/Modify, `after_tool` -> Keep/Annotate, `on_prompt` -> Continue/Note, `on_turn_end`), all defaulted, failures as `Err(String)`. `TurnOptions` gains `hooks`, `hook_timeout` (5 s) and `prompt`; each hook call is time-bounded and panic-isolated (reported, treated as no opinion). `before_tool` runs before footprint checks and scheduling, so a changed call is checked as what it now is. Every decision is a `TurnEvent::Hook` step line (shown as a step in chat and terminal). Hosts: `SourceRegistry::set_hooks`/`hooks()` carry them to the session. Lua: manifest `contributions.agent_hooks`, entrypoint functions `before_tool(call)` (nil, `{deny=…}` or `{arguments=…}`), `after_tool(call, result)` and `on_prompt(text)` (nil or a string note), `on_turn_end(info)`; run in the budgeted VM on a blocking thread, failures count toward auto-disable, and a disabled plugin has no opinion. Structured turns fire `on_turn_end` too (`structured_answer`, `invalid_answer`). Not verified with a live model.
