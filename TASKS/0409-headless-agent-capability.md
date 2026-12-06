# 0409 HeadlessAgent capability in fm-application

Status: done
Priority: medium
Subsystem: backend, agent, cli
Depends on: 0399, 0405, 0408

## Context
Architecture review of 2026-12-06 (agent harness). `fm-cli agent` (0399) drove `stream_chat_reply`
in a scratch workspace and conversation it deleted afterwards, rewrote the user's saved chat role
for `--profile`, had no endpoint or model override, no step or time limits, one turn, and an
approval request aborted the run. Everything useful for evaluations (an ephemeral endpoint, limits,
auto-approval, a trajectory) lived in no capability a test or another host could call.

## Acceptance Criteria
- A public headless entry point in `fm-application` that runs the shared `AgentSession` (no third
  copy of the loop) and returns the 0408 `Trajectory`, the answer, summed usage and wall time
- The model is the chat role, a saved profile used as it is, or an endpoint named for the run
  (base URL, model id, API key read from a named environment variable); nothing is persisted
- Policy mode, step limit, wall-clock timeout, auto-approve, commands and web are request fields
- `fm-cli agent` is flag parsing and printing: `--endpoint --model --api-key-env --profile
  --allow-edits --allow-exec --allow-web --auto-approve --max-steps --timeout --native-tools
  --text-tools --trajectory --atif --json`; existing flags keep working; `--profile` no longer
  touches the saved settings
- Tests with scripted models; the architecture test still passes

## Implementation Notes
- `agent/headless.rs`: `HeadlessRequest`, `HeadlessModel` (`ChatRole`, `Endpoint`,
  `SavedProfile`), `HeadlessReport`, `HeadlessError`; `run_with` is generic over the crate-private
  `ChatGenerator`, `FileManagerService::run_headless_agent` (in `service/headless.rs`) picks it.
- `llm_profiles/direct.rs`: `EndpointGenerator` (ephemeral OpenAI-compatible endpoint, one
  transport call per generation, native tools or text protocol) and `ProfileGenerator` (one saved
  profile for every role). `generation::shape_tools` is the one place that decides how tool
  exchanges travel, shared with the saved-profile path.
- The session runs through `AgentSession::run` (not `run_reporting`) so the recorder sees raw
  events; `AgentSession::limit_steps` carries the step limit. `ChatTurn` is reused as the turn host.
- Approvals: the request's `auto_approve` answers every approval the policy asks for with yes,
  otherwise with no (the model is told the person declined and the run goes on).

## Agent Notes
- Done and unit-tested against scripted models (read-only run, denied edit, edit with tier,
  no-match edit, declined and auto-approved approvals, step limit, timeout, native vs text tools,
  bad folder or prompt) and the endpoint adapter against a fake transport.
- Not verified here: the real reqwest path against a live endpoint (see 0410's notes for the smoke
  run), `--allow-exec` end to end (the command runner is the app's shared one; only the policy gate
  is exercised by the tool-call tests of 0392), and a saved profile through the keychain (`fm-cli`
  builds the service with the in-memory credential store, as in 0399, so cloud profiles that keep
  their key in the OS keychain still do not work; use `--endpoint` with `--api-key-env`).
- Headless skills: only the working folder's own skill folders are read (`SkillScope::WorkingFolder`)
  so a task reads the same on every machine; no notes, no MCP sources.
- A note proposal (`propose_note`) ends a headless run as "needs a person".
