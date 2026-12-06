# 0405 Absorb the turn shell into AgentSession::run

Status: done
Priority: medium
Subsystem: backend, agent
Depends on: 0381, 0401

## Context
Candidate 2 of the 2026-12-14 architecture review of tasks 0375–0401. `AgentSession` is deep, but
`chat_agent::run` (`agent/chat_agent.rs`, around line 217) and `terminal_assist::ask_turn`
(`agent/terminal_assist/mod.rs`, around line 345) each wrap it in a near-identical shell:

- build `SessionSetup` and `RunScope`
- an event closure that maps the same eight `TurnEvent` variants (`Line`, `Step`/`LoopStopped`/
  `SourceNote`/`Hook`, `Progress`, `Steered`, `Approval`, `Usage`, `FileChanged`) into a host DTO
  family
- a `UsageTally` and step lines
- a `TurnEnd` match into a host result

About 150 lines per host. A turn-flow change (a new `TurnEvent`, a new end state) lands twice and
the two copies drift. The headless CLI (0399) is a third host and would need a third copy.

## Acceptance Criteria
- A host passes `AgentSession::run` a small mapper (delta, step, progress, approval, file changed,
  usage) and gets back a neutral result (`TurnEnd` already reduced to answer / note proposal /
  stopped, plus the accumulated steps and usage); it no longer matches `TurnEvent` itself
- Chat and terminal each shrink to setup, their DTO mapping and their interrupt types
- The turn flow (step accumulation, usage tally, end-state reduction) is tested once, through the
  session, not once per host
- No change in the events either host emits: existing chat and terminal tests pass unchanged; add
  a test per `TurnEvent` variant at the shared seam
- No `FileManagerService` or DTO type enters `agent_host`

## Implementation Notes
- Start by diffing the two closures and the two `TurnEnd` matches and listing what truly differs
  (the review expects: the DTO family, the interrupt type `I`, and the terminal's steering). If the
  shared part is smaller than ~100 lines, say so in Agent Notes and stop at what is shared.
- The mapper should be a small trait or a struct of closures with host DTOs behind it, so
  `agent_host` stays free of `fm_transport_dto` types. See 0401 for how the ledger was injected
  the same way.
- Keep cancellation and the "stopped by the person" flag in the host (as in 0402).
- Check `fm-cli` (0399): does it have its own turn shell? If so, migrate it here too, or record
  why not.

## Agent Notes
- Done. New `agent_host/turn_report.rs`: `TurnSink` (line, step, progress, steered, approval,
  file_changed; each host implements it in its own DTOs: `ChatSink`, `TerminalSink`), `StepLog`
  (steps kept with the reply; chat limits lines to 200 bytes, the terminal keeps them whole),
  `TurnOutcome` (`Answered`, `Empty`, `Cancelled`, `Interrupted`; the step limit and the
  repetition guard become `Answered`) and `AgentSession::announce_source_notes` /
  `run_reporting`, which also adds the usage line.
- What truly differed, as the review expected: the DTO family, the interrupt type, how each host
  reacts to the outcome (chat turns `Cancelled` into an error, the terminal into an empty reply
  and holds an interrupted call). The host still matches `TurnOutcome` for that, but no longer
  `TurnEvent` or `TurnEnd`.
- Line counts barely moved (the sinks are DTO mapping); the gain is that the event fan-out, step
  accumulation, usage tally and end reduction exist once. Existing chat and terminal tests pass
  unchanged. `fm-cli` (0399) does not use `AgentSession`, so it has no shell to migrate.
