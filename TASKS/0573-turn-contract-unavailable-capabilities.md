# 0573 Turn contract: stop when a required capability is not offered

Status: done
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
- 2027-01-01 claude: phase 1 implemented in `packaging/sendril/src/contract.rs`. Agents have
  `requires`, runs have `--require TOOL`. `Offer::of` works out per turn which tools are offered and
  can run, and who withheld the others (`agent`, `flags`, `policy`, `host`); a missing requirement
  ends the turn with exit code 1 before any model call, and in a chat nothing of it is remembered.
- "Executable" includes the approval: without a person, `--auto-approve` or an `allow` rule, a tool
  that must be asked about counts as missing. With `--plan` a tool the approved plan would allow is no
  missing requirement if someone can approve the plan; the record has it withheld by `policy`. A rule with a pattern denies some calls only, so the tool still counts as there.
- Team members and sub-agents are held to their file's `requires` too (`Crew::offer`), or an agent
  would be checked as `/name` and not as a member. Jobs the lead hands over get no `tools` event of
  their own: a member's calls are not in the trajectory either.
- `agent_limit`'s rules are reused as the agent's limit. Besides the registry query
  (`ToolRegistry::offered`) `fm-agent` gained the trajectory event and the front matter field.
- The app's agent host reads `requires` but does not check it (no second host needs it yet).
- Protocols: the check is before the model call, so it is the same for text and native calls. How
  each reports a denied call was not looked into.
