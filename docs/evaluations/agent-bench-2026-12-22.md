# Agent benchmark 2026-12-22

264 runs from `results.jsonl`. Success is the task's own `check.sh`; token, call and
approval figures are means per run over the runs that reported them (`n/a`: the harness reports
nothing parseable). Input is every prompt token the model read, cached ones included (mcode
reports its cache reads apart; they are added); Cached is the part of it read from the cache.
Wall time is the harness run alone.

| Harness | Version | Model | Label | Runs | Success | Input | Output | Cached | Model calls | Tool calls | Approvals | Wall s |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| gptme | 0.39.0 | Muse-Glimmer-30B-oQ4e | muse30b | 22 | 95 % (21/22) | n/a | n/a | n/a | n/a | n/a | n/a | 146.3 |
| mcode | 0.9.0 | Muse-Glimmer-30B-oQ4e | muse30b-ptc | 22 | 100 % (22/22) | 124243 | 1305 | 107737 | n/a | n/a | n/a | 156.8 |
| mcode | 0.9.0 | Muse-Glimmer-30B-oQ4e | muse30b-direct | 22 | 95 % (21/22) | 148329 | 1366 | 133804 | n/a | n/a | n/a | 166.0 |
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-native2 | 22 | 100 % (22/22) | 47261 | 1216 | 45303 | 8.8 | 9.1 | 1.5 | 79.8 |
| sendril | sendril 0.1.0-alpha.1 | Muse-Glimmer-30B-oQ4e | muse30b-sendril2 | 22 | 100 % (22/22) | 30355 | 1097 | 28860 | 7.9 | 8.2 | 0.0 | 73.2 |
| sendril | sendril 0.1.0-alpha.1 | Muse-Glimmer-30B-oQ4e | muse30b-sendril3 | 22 | 100 % (22/22) | 34804 | 1155 | 33326 | 8.9 | 9.3 | 0.0 | 74.6 |
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-3reps | 66 | 100 % (66/66) | 44771 | 1105 | 42978 | 8.4 | 8.7 | 1.4 | 73.2 |
| sendril | sendril 0.2.0 | Muse-Glimmer-30B-oQ4e | muse30b-3reps | 66 | 100 % (66/66) | 58664 | 1525 | 56617 | 11.6 | 12.0 | 0.0 | 95.4 |

## Success per task

| Task | gptme (muse30b) | mcode (muse30b-ptc) | mcode (muse30b-direct) | fm-cli (muse30b-native2) | sendril (muse30b-sendril2) | sendril (muse30b-sendril3) | fm-cli (muse30b-3reps) | sendril (muse30b-3reps) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 001 find-file-by-description | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 002 summarise-folder | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 003 rename-by-pattern | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 004 refactor-function-across-files | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 005 fix-failing-unit-test | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 006 organise-into-folders | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 007 count-todos | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 008 sum-csv-column | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 009 make-env-example | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 010 remove-duplicate-files | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 011 json-to-csv | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 012 add-license-headers | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 013 fix-broken-links | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 014 add-changelog-entry | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 015 find-largest-file | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 016 change-port-everywhere | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 017 extract-function-to-module | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 018 fix-off-by-one | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 019 write-missing-tests | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 020 organise-by-date | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 021 sort-unique-names | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |
| 022 name-failing-tests | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 3/3 | 3/3 |

## How these runs were made

- Local oMLX (`http://127.0.0.1:8001/v1`), `Muse-Glimmer-30B-oQ4e`, native tool calls, 22 tasks,
  one harness at a time. `muse30b-3reps` is three repetitions of `fm-cli` and `sendril` (binaries
  built at `613eae1b`, before 0.3.0). The other rows are the single runs of
  [2026-12-21](agent-bench-2026-12-21-muse.md), kept for comparison.
- **`fm-cli`:** 66/66, about the same cost as its single run.
- **`sendril` 0.2.0:** 66/66, but more model calls than its earlier builds (median per task 10.5,
  against 8 for `muse30b-sendril3` and 7.5 for `fm-cli`) and so more tokens and time. Largest on
  tasks 003, 006 and 009. The cause has not been traced.
- **Still missing:** repetitions for `gptme` and `mcode`, and a hosted model.


## Rerun of `sendril` without the unattended todo list (2026-12-23)

The extra calls of `sendril` 0.2.0 were updates of the `todo` list, now offered only when someone
follows the run. One run per task (`muse30b-todofix`): 21/22, 37.6k input tokens, 8.5 model calls
(median 7), 64 s a run; `fm-cli` in the three-repetition run had 44.8k, 8.4 (median 7) and 73 s.
The failed task (017) then passed five times out of five (`muse30b-todofix-017`).
