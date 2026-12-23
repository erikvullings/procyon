# 0474 Measured comparison with MiniMax Code and gptme

Status: done (hosted model skipped; gptme and mcode ran once each, not three times)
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

## Start here
- Headless runner: `apps/fm-cli/src/main.rs`, `crates/fm-application/src/agent/headless.rs`.
- Existing evaluation docs: `docs/evaluations/`.

## Steps
1. Create `fixtures/agent-bench/tasks/NNN-<name>/` folders, each with `task.md` (the prompt),
   `workspace/` (starting files) and `check.sh` (exit 0 = pass). Start with 20 tasks across: find a
   file by description, summarise a folder, rename by pattern, refactor a function across 3 files,
   fix a failing unit test, organise files into folders.
2. Create `scripts/agent-bench/run.mjs`: for each harness × task × repetition (3), copy `workspace/`
   to a temp dir, run the harness with a timeout (10 min), run `check.sh`, collect tokens from each
   harness's output/log, write `results.jsonl`.
3. Harness commands (pinned versions recorded in the results): `fm-cli` headless,
   `gptme --non-interactive "<prompt>"`, `mcode exec "<prompt>"`. All three use the same
   OpenAI-compatible base URL and model.
4. `scripts/agent-bench/report.mjs` turns `results.jsonl` into
   `docs/evaluations/agent-bench-<date>.md` (success rate, tokens in/out/cached, calls, wall time,
   per harness and model).
5. Run once with one hosted model and one local ~30B model; commit the report.

## Verify
- `node scripts/agent-bench/run.mjs --harness fm-cli --task 001 --reps 1` runs end to end.
- The report renders and every number traces to `results.jsonl`.

## Out of scope
- Running the benchmark in CI (it needs a model endpoint).

## Agent Notes
- 2026-12-19 claude: drafted from the fm-agent review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: steps 1-4 done, step 5 not. 22 tasks under `fixtures/agent-bench/tasks/`
  (each with a reference `solution.sh`, so `scripts/agent-bench.test.mjs` proves every check fails
  untouched and passes solved), `scripts/agent-bench/{lib,run,report}.mjs`, usage in
  `fixtures/agent-bench/README.md`. Smoke-run: oracle harness passes; `fm-cli` against a dead
  endpoint reports the failure into `results.jsonl` as designed. Not done: the measured runs and
  `docs/evaluations/agent-bench-<date>.md`; they need a hosted model, a local ~30B model and
  installed `gptme` and `mcode` (neither is on this machine), and the `gptme`/`mcode` command
  templates are unverified against real installs. Reruns after 0463/0465/0467/0468 use `--label`.
- 2026-12-21 claude: measured runs done and written up in `docs/evaluations/agent-bench-2026-12-21.md`
  (qwen3:14b through local Ollama; 10 of 22 tasks, one run each; `fm-cli` text 7/10, native 6/10,
  `gptme` 3/10, `mcode` 0/10 = integration failure, EMPTY_RESPONSE). Not done: a hosted model (no key;
  Ollama cloud models retired or paid), a ~30B local model, 3 repetitions, all 22 tasks, and the
  reruns after 0463, 0465, 0467, 0468 (the numbers are the baseline for those). `gptme` and `mcode`
  were installed temporarily and removed afterwards.
- 2026-12-21 claude, review follow-up: the runner caps captured output (4 MiB, keeps the end),
  kills the whole process group on a timeout, and removes its trajectory and settings folders; the
  README warns that `--allow-exec --auto-approve` runs on the host. Open for the reasons above:
  hosted and ~30B local models (no key, no large model installed), 3 repetitions and all 22 tasks
  (hours of local GPU time per harness), and the reruns after 0463/0465/0467/0468 (those landed
  before any baseline existed, so there is nothing to compare with; use `--label` from the next
  change on).
- 2026-12-22 claude: three repetitions of `fm-cli` and `sendril` 0.2.0 on Muse-Glimmer-30B, 66/66
  each (`docs/evaluations/agent-bench-2026-12-22.md`). `sendril` 0.2.0 makes about 30 % more model
  calls than `fm-cli` and its own earlier builds; not traced.
- 2026-12-23 claude: the extra calls were `todo` updates; offered only when someone follows the run
  now. 21/22 on one run per task, calls on a par with `fm-cli`.
- 2026-12-23 claude: hosted model **skipped** by the maintainer's decision. Closed with that: gptme and
  mcode ran once each on Muse, not three times.
