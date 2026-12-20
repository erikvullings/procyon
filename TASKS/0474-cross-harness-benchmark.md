# 0474 Measured comparison with MiniMax Code and gptme

Status: open
Priority: medium
Subsystem: agent, cli, docs
Depends on: 0411

## Context
`docs/evaluations/fm-agent-harness-comparison-2026-12-19.md` compares the harnesses by design only.
Whether 0463–0469 pay off needs numbers on the same model and tasks. MiniMax Code's report shows
that harnesses converge on quality but differ up to 3× in tokens per task.

## Acceptance Criteria
- A task set of 20–40 file-and-code tasks that suit Procyon (find, summarise, refactor across
  files, fix a failing test, organise a folder), each with an automatic check, under
  `fixtures/agent-bench/`.
- A runner script drives `fm-cli` headless, `gptme` non-interactive and `mcode exec` against the
  same OpenAI-compatible endpoint and model (one hosted, one local ~30B), fresh copy per run, 3
  repetitions.
- Reported per harness: success rate, input/output/cached tokens, model calls, wall time, tool
  calls, approvals needed. Results in `docs/evaluations/agent-bench-<date>.md`.
- Rerun after each of 0463, 0465, 0467, 0468 lands.

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
