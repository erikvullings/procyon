# 0573 Turn contract: stop when a required capability is not offered

Status: open
Priority: medium
Subsystem: agent
Depends on: none

## Context
Sendril decides which tools a turn may use, but the model is never told when a capability the
turn needs is missing. `packaging/sendril/src/session.rs` `agent_limit` narrows the run to an
agent's `tools` list and names unknown tools to the person (`not tools of this run`). The model
then answers with whatever tools remain, so a request that needs a missing tool can end in a guess
or in a different tool doing the job. Denied calls do get a policy reason back
(`crates/fm-agent/src/policy.rs`), but that happens only after the model has already chosen.

Idea from Odysseus (`docs/AGENT_TURN_CONTRACT.md`, design only; AGPL, no code): before the model is
called, check `required <= offered <= executable`. An unavailable requirement stops the turn with
an honest reply and no inference, rather than substitution.

## Acceptance Criteria
- An agent (or a CLI run) can declare the capabilities it requires. If one is not offered or not
  executable in this run, the turn ends before any model call with a message naming it.
- With no declared requirements, behaviour is unchanged (no regression for today's runs).
- The offered set and its source (agent limit, CLI flags, host capability) are recorded once per
  turn in the trajectory file, so "why was this tool not used?" can be answered from the record.
- Tests in `packaging/sendril` with a scripted model: a turn whose requirement is missing makes no
  model call; a satisfied one runs as before.

## Implementation Notes
- Phase 1 (deterministic, no extra model call): a `requires` list next to `tools` in the agent
  definition (0400, Markdown agents) and a CLI option for the same. Check at turn start against the
  registry and the host's capabilities (`ToolContext` fields such as `commands`, `web`, `notes`).
  "Executable" means the host provides what the tool needs, not merely that it is registered.
- Phase 2 (later, only if phase 1 proves useful): infer requirements from the person's request
  with a cheap classification call. It costs a model call per turn, so it is not part of this task.
- Keep the check in `packaging/sendril` (the CLI host), not in `fm-agent`, unless a second host
  needs it; `fm-agent` gains at most a `ToolRegistry` query for "is this tool registered".
- Reuse `agent_limit`'s result shape (denied, unknown) rather than a parallel structure.

## Agent Notes
- 2026-12-31 claude: planned from reading `agent_limit` (session.rs ~446-492) and the unknown-tool
  path (~1001-1018). Not started. Not yet checked whether the text protocol reports a denied tool
  differently from native calls.
