# Agent benchmark 2026-12-21, Muse-Glimmer-30B on oMLX

115 runs from `results.jsonl`. Success is the task's own `check.sh`; token, call and
approval figures are means per run over the runs that reported them (`n/a`: the harness reports
nothing parseable). Wall time is the harness run alone.

| Harness | Version | Model | Label | Runs | Success | Input | Output | Cached | Model calls | Tool calls | Approvals | Wall s |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-text | 22 | 0 % (0/22) | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 | 6.8 |
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-native | 22 | 77 % (17/22) | 55001 | 1322 | 52920 | 9.9 | 10.0 | 1.0 | 92.4 |
| gptme | 0.39.0 | Muse-Glimmer-30B-oQ4e | muse30b | 22 | 95 % (21/22) | n/a | n/a | n/a | n/a | n/a | n/a | 146.3 |
| mcode | 0.9.0 | Muse-Glimmer-30B-oQ4e | muse30b-ptc | 22 | 100 % (22/22) | 16507 | 1305 | 107737 | n/a | n/a | n/a | 156.8 |
| mcode | 0.9.0 | Muse-Glimmer-30B-oQ4e | muse30b-direct | 22 | 95 % (21/22) | 14524 | 1366 | 133804 | n/a | n/a | n/a | 166.0 |
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-text2 | 5 | 0 % (0/5) | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 | 14.0 |

## Success per task

| Task | fm-cli (muse30b-text) | fm-cli (muse30b-native) | gptme (muse30b) | mcode (muse30b-ptc) | mcode (muse30b-direct) | fm-cli (muse30b-text2) |
|---|---:|---:|---:|---:|---:|---:|
| 001 find-file-by-description | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 | 0/1 |
| 002 summarise-folder | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 |
| 003 rename-by-pattern | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 | 0/1 |
| 004 refactor-function-across-files | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 |
| 005 fix-failing-unit-test | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 |
| 006 organise-into-folders | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 |  |
| 007 count-todos | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 008 sum-csv-column | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 009 make-env-example | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 010 remove-duplicate-files | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 |  |
| 011 json-to-csv | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 012 add-license-headers | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 013 fix-broken-links | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 014 add-changelog-entry | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 015 find-largest-file | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 016 change-port-everywhere | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 017 extract-function-to-module | 0/1 | 1/1 | 0/1 | 1/1 | 1/1 |  |
| 018 fix-off-by-one | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 019 write-missing-tests | 0/1 | 1/1 | 1/1 | 1/1 | 0/1 |  |
| 020 organise-by-date | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 |  |
| 021 sort-unique-names | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |
| 022 name-failing-tests | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 |  |

## How these runs were made

- **Endpoint and model:** a local oMLX at `http://127.0.0.1:8001/v1`, `Muse-Glimmer-30B-oQ4e`, no
  API key. The server reports 1,048,576 tokens of context (1M); `mcode` was given
  `--context-limit 1048576 --output-limit 32768`. `fm-cli` and `gptme` have no context setting
  that applies here (`gptme` uses "closest match" metadata for an unknown model name).
- **Set:** all 22 tasks, one run each, 400 s per run, one harness at a time on the GPU (the
  `fm-cli` runs finished before the others started), so wall times are comparable.
- **`gptme` 0.39.0:** `--non-interactive --model local/Muse-Glimmer-30B-oQ4e`; prints no token
  counts. **`mcode` 0.9.0:** `exec --permission full`, a custom OpenAI-completions provider, once
  with `--ptc` (`run_code` scripts, `muse30b-ptc`) and once with `--no-ptc` (`muse30b-direct`); its
  token figures come from the JSON result, where "cached" is cache-read tokens.
- **`fm-cli`:** native tool calls work (17/22). **The text tool protocol failed on every run
  (0/22 and 0/5) in about 7 s with "the model endpoint failed or is unreachable"**, so those rows
  measure a connection or request problem between the text path and oMLX, not the model. That is
  a bug to find; it did not occur with Ollama earlier today.
- **Noise:** one run per task: every rate has about ±10 points of spread at these levels, and the
  differences between `gptme` (21/22), `mcode` (22/22 and 21/22) are one task each, so they do not
  rank the harnesses. What the data does say: a 30B model on oMLX solves nearly everything
  that `qwen3:14b` on Ollama failed on, `mcode`'s EMPTY_RESPONSE of the earlier run was a
  property of that model and endpoint, and `fm-cli` with native tools uses 3 to 4 times the input
  tokens of `mcode` per run (55k against 15 to 17k) at a lower success rate (77 % against 95 to
  100 %); `mcode` has a larger cached share, which suggests its prompt prefix is reused better.
- **`mcode` ptc against direct:** 22/22 against 21/22, 157 s against 166 s, 16.5k against 14.5k
  input tokens: no measurable difference for these tasks (same conclusion as for `run_code` in
  `agent-bench-2026-12-21.md`).
