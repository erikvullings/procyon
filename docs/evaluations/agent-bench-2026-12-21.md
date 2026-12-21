# Agent benchmark 2026-12-21

40 runs from `results.jsonl`. Success is the task's own `check.sh`; token, call and
approval figures are means per run over the runs that reported them (`n/a`: the harness reports
nothing parseable). Wall time is the harness run alone.

| Harness | Version | Model | Label | Runs | Success | Input | Output | Cached | Model calls | Tool calls | Approvals | Wall s |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| fm-cli | fm-cli 0.8.0-17 | qwen3:14b | local-native | 10 | 60 % (6/10) | 23169 | 2617 | 20707 | 4.8 | 4.6 | 1.0 | 144.1 |
| fm-cli | fm-cli 0.8.0-17 | qwen3:14b | local-text | 10 | 70 % (7/10) | 9086 | 3062 | 8624 | 4.1 | 5.7 | 0.9 | 180.4 |
| gptme | 0.39.0 | qwen3:14b | local | 10 | 30 % (3/10) | n/a | n/a | n/a | n/a | n/a | n/a | 248.6 |
| mcode | 0.8.9 | qwen3:14b | local-ptc | 10 | 0 % (0/10) | 1612 | 1120 | 12790 | n/a | n/a | n/a | 107.2 |

## Success per task

| Task | fm-cli (local-native) | fm-cli (local-text) | gptme (local) | mcode (local-ptc) |
|---|---:|---:|---:|---:|
| 001 find-file-by-description | 0/1 | 1/1 | 0/1 | 0/1 |
| 002 summarise-folder | 1/1 | 0/1 | 1/1 | 0/1 |
| 004 refactor-function-across-files | 1/1 | 1/1 | 1/1 | 0/1 |
| 005 fix-failing-unit-test | 1/1 | 1/1 | 0/1 | 0/1 |
| 007 count-todos | 0/1 | 0/1 | 0/1 | 0/1 |
| 008 sum-csv-column | 0/1 | 1/1 | 0/1 | 0/1 |
| 011 json-to-csv | 1/1 | 1/1 | 0/1 | 0/1 |
| 013 fix-broken-links | 0/1 | 0/1 | 0/1 | 0/1 |
| 016 change-port-everywhere | 1/1 | 1/1 | 1/1 | 0/1 |
| 018 fix-off-by-one | 1/1 | 1/1 | 0/1 | 0/1 |

## How these runs were made

- **Model and endpoint:** `qwen3:14b` (thinking on) through a local Ollama's OpenAI-compatible
  `/v1` endpoint, the same for every harness. One run (`--reps 1`) of 10 of the 22 tasks (001, 002,
  004, 005, 007, 008, 011, 013, 016, 018), 300 s per run. Two harness runs shared the GPU at any
  time, so **wall times are inflated and only comparable within a row, not across harnesses**.
- **`fm-cli`:** a release build of this tree (`0.8.0-17`), once with the text tool protocol
  (`local-text`) and once with `--native-tools` (`local-native`).
- **`gptme` 0.39.0:** `--non-interactive --model local/qwen3:14b`. It often did not exit after the
  work was done and was killed at the 300 s limit (6 of 10 runs); its check still ran on the result.
  It prints no token counts, so those columns are `n/a`.
- **`mcode` (MiniMax Code) 0.8.9:** `exec --permission full`, a custom OpenAI-completions provider.
  **0/10 is an integration failure, not a measure of the harness:** every run ended with
  `EMPTY_RESPONSE` (the model's reply was reasoning only; Ollama streams it as `reasoning`, which
  `mcode` does not seem to turn into an answer). Raising the output limit from 4096 to 16384 tokens
  and adding `/no_think` did not help, and reasoning cannot be switched off for a custom provider.
  Its token columns come from the last JSON result and mean little for the same reason. It needs a
  model or endpoint it supports to be measured at all.
- **Not measured:** a hosted model. The Ollama cloud models listed on this machine are retired or
  need paid credits, and no API key exists in the environment (none was created). The ~30B local
  model of the task text was not run either: `qwen3:14b` is the largest local chat model installed.
- **Noise:** one run per task means every success rate has a spread of about ±15 points. The
  60 % against 70 % of `local-native` and `local-text` is one task and says nothing. What the data
  does show: `fm-cli` solves about two thirds of these tasks with a 14B model, `fm-cli` used fewer
  input tokens with the text protocol (9.1k against 23.2k per run, because each native step
  resends tool specifications), and `007 count-todos` and `013 fix-broken-links` fail for every
  harness, so they are model-limited rather than harness-limited.
- **Cleanup:** `gptme` and `mcode` were installed into a temporary folder (a Python venv and an npm
  prefix), their config and log folders were removed afterwards, and nothing of them remains.

## `run_code` A/B (task 0469)

Same model, tasks 002, 007, 008, 013, 015 and 016, two runs each, `PROCYON_RUN_CODE=0` against
`=1`, 300 s per run, two runs sharing the GPU:

| | Success | Input tokens | Output tokens | Model calls | Tool calls | Wall s |
|---|---:|---:|---:|---:|---:|---:|
| `run_code` off | 4/12 | 6173 | 2264 | 2.9 | 3.7 | 207.9 |
| `run_code` on | 3/12 | 6340 | 2196 | 2.8 | 2.8 | 213.4 |

The tool was offered and used (checked on a trajectory: two `run_code` calls on
`015 find-largest-file`, the script reading every file through `read_file`). The difference is
inside the noise: no fewer model calls, no fewer tokens, no better success. These six tasks look at
at most a handful of files, which is where a script has the least to save; its case is a folder with
hundreds of files, which this set does not have. **Decision: the setting stays off by default.**

**Local against hosted model, for these tests.** Only a local model could be run, so this part is
reasoning rather than measurement. A 14B thinking model writes working JavaScript for simple loops
but picks the expensive way (`read_file` on every file to get a size) and sometimes spends its
whole budget thinking (runs ending at the time limit with zero calls). A larger hosted model is
likely to write tighter scripts and to use fewer rounds, so the gain a script offers (fewer round
trips) matters most with a slow or small local model, where each round costs seconds, while the
quality of the script matters most with a small model, where it is worst. Both effects argue for
repeating this A/B on a hosted model and on a ~30B local one with a larger set of tasks before
turning `run_code` on; `scripts/agent-bench/run.mjs` takes `--label` and the environment variable,
so it is a two-line rerun.
