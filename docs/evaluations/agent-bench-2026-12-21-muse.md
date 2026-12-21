# Agent benchmark 2026-12-21, Muse-Glimmer-30B on oMLX

198 runs from `results.jsonl` (the runs made while the oMLX server was down or the host was being fixed are left out: `muse30b-text2` to `-text5`). Success is the task's own `check.sh`; token, call and
approval figures are means per run over the runs that reported them (`n/a`: the harness reports
nothing parseable). Input is every prompt token the model read, cached ones included (mcode
reports its cache reads apart; they are added); Cached is the part of it read from the cache.
Wall time is the harness run alone.

| Harness | Version | Model | Label | Runs | Success | Input | Output | Cached | Model calls | Tool calls | Approvals | Wall s |
|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-text | 22 | 0 % (0/22) | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 | 6.8 |
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-native | 22 | 77 % (17/22) | 55001 | 1322 | 52920 | 9.9 | 10.0 | 1.0 | 92.4 |
| gptme | 0.39.0 | Muse-Glimmer-30B-oQ4e | muse30b | 22 | 95 % (21/22) | n/a | n/a | n/a | n/a | n/a | n/a | 146.3 |
| mcode | 0.9.0 | Muse-Glimmer-30B-oQ4e | muse30b-ptc | 22 | 100 % (22/22) | 124243 | 1305 | 107737 | n/a | n/a | n/a | 156.8 |
| mcode | 0.9.0 | Muse-Glimmer-30B-oQ4e | muse30b-direct | 22 | 95 % (21/22) | 148329 | 1366 | 133804 | n/a | n/a | n/a | 166.0 |
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-native2 | 22 | 100 % (22/22) | 47261 | 1216 | 45303 | 8.8 | 9.1 | 1.5 | 79.8 |
| fm-cli | fm-cli 0.8.0-17 | Muse-Glimmer-30B-oQ4e | muse30b-text6 | 22 | 0 % (0/22) | 2059 | 97 | 1835 | 1.0 | 0.0 | 0.0 | 6.8 |
| sendril | sendril 0.1.0-alpha.1 | Muse-Glimmer-30B-oQ4e | muse30b-sendril | 22 | 100 % (22/22) | 70811 | 1071 | 69291 | 8.0 | 8.5 | 0.0 | 64.9 |
| sendril | sendril 0.1.0-alpha.1 | Muse-Glimmer-30B-oQ4e | muse30b-sendril2 | 22 | 100 % (22/22) | 30355 | 1097 | 28860 | 7.9 | 8.2 | 0.0 | 73.2 |

## Success per task

| Task | fm-cli (muse30b-text) | fm-cli (muse30b-native) | gptme (muse30b) | mcode (muse30b-ptc) | mcode (muse30b-direct) | fm-cli (muse30b-native2) | fm-cli (muse30b-text6) | sendril (muse30b-sendril) | sendril (muse30b-sendril2) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 001 find-file-by-description | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 002 summarise-folder | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 003 rename-by-pattern | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 004 refactor-function-across-files | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 005 fix-failing-unit-test | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 006 organise-into-folders | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 007 count-todos | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 008 sum-csv-column | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 009 make-env-example | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 010 remove-duplicate-files | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 011 json-to-csv | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 012 add-license-headers | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 013 fix-broken-links | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 014 add-changelog-entry | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 015 find-largest-file | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 016 change-port-everywhere | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 017 extract-function-to-module | 0/1 | 1/1 | 0/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 018 fix-off-by-one | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 019 write-missing-tests | 0/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 020 organise-by-date | 0/1 | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 021 sort-unique-names | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |
| 022 name-failing-tests | 0/1 | 1/1 | 1/1 | 1/1 | 1/1 | 1/1 | 0/1 | 1/1 | 1/1 |

## How these runs were made

- **Endpoint and model:** a local oMLX at `http://127.0.0.1:8001/v1`, `Muse-Glimmer-30B-oQ4e`, no
  API key. The server reports 1,048,576 tokens of context (1M); `mcode` was given
  `--context-limit 1048576 --output-limit 32768`. `fm-cli`, `sendril` and `gptme` have no context
  setting that applies here.
- **Set:** all 22 tasks, one run each, 400 s per run, one harness at a time on the GPU.
- **`gptme` 0.39.0** prints no token counts. **`mcode` 0.9.0**: `exec --permission full`, once with
  `--ptc` (`muse30b-ptc`) and once with `--no-ptc` (`muse30b-direct`); its JSON reports input and
  cache reads apart, so this report adds them (before, its input read 14.5k to 16.5k, which is why
  it looked cheap: it reads 124k to 148k prompt tokens per task, the most of the four).
- **`fm-cli` native, before and after:** `muse30b-native` (17/22) stopped five tasks. Traced in
  trajectories: the model wrote `todo.todo`, the harness refused it as an unknown tool until the
  repeat guard ended the turn (010, 020), and the 24-step cap ended the others (001, 006). Fixed in
  `sendril-agent` (a `namespace.tool` name resolves to the tool; no step limit by default):
  `muse30b-native2` is 22/22.
- **`fm-cli` text protocol (0/22):** the endpoint is fine. The model puts everything in
  `reasoning_content` and never writes a `TOOL {...}` line in the content, so a text-protocol turn
  ends after one call with no tool call. A reasoning-only reply is now read as the reply (it used
  to fail as "endpoint unreachable"), but the model still never calls a tool this way. Use native
  tool calls with this model.
- **`sendril` CLI** (`packaging/sendril`, same harness crates, own host): `muse30b-sendril` read
  71k input tokens per task, 41k more than `fm-cli`'s per-call prompt explained. Cause: a bug in
  `sendril-agent` 0.1.0's `join_path` (a path under the filesystem root lost its leading `/`), which
  made the CLI read the launch folder's `CLAUDE.md` as "instructions above the working folder"
  (3.8k tokens per call), plus the person's own skills catalogue (1.2k). After the fix and with an
  empty home folder in the benchmark, `muse30b-sendril2` reads 30k tokens per task.
- **Noise:** one run per task; one task is 4.5 points. The 22/22 harnesses (`mcode` ptc, `fm-cli`
  native, `sendril`) do not rank against each other, and their wall times (65 to 157 s) differ
  mostly through the number of model calls the model chose to make (8 to 9 per task for `fm-cli`
  and `sendril`; per-call time was about equal when I compared a task call by call).
