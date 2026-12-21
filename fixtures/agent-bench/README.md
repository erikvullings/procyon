# Agent benchmark fixtures (task 0474)

22 small file-and-code tasks that suit Procyon: find, summarise, rename, refactor across files,
fix a failing test, organise a folder. Each `tasks/NNN-name/` holds

- `task.md`: the prompt, the same for every harness;
- `workspace/`: the starting files, copied fresh for every run;
- `check.sh`: exit 0 = pass, run inside the folder after the harness finished;
- `solution.sh`: a reference solution that proves the check can pass (never shown to a harness).

`node --test scripts/agent-bench.test.mjs` asserts for every task that the check fails on the
starting files and passes after the solution, so a broken check cannot skew a comparison.

## Running

> **The model runs commands on this computer.** `fm-cli` is started with `--allow-exec
> --auto-approve`, and `gptme` and `mcode` run with whatever rights their templates give them. The
> only boundary is the task's temporary working folder, and with `fm-cli` the OS sandbox where one
> exists (Seatbelt on macOS; a Linux sandbox when bubblewrap is installed). Use a model you
> trust the endpoint of, never point `--folder`-style paths at real data, and run it in a
> throwaway user account or container if the model is not one you know.

All harnesses use the same OpenAI-compatible endpoint and model.

```bash
node scripts/agent-bench/run.mjs --harness fm-cli --harness gptme --harness mcode \
  --endpoint http://127.0.0.1:1234/v1 --model qwen3-30b --reps 3 --label before-0467
node scripts/agent-bench/report.mjs        # docs/evaluations/agent-bench-<date>.md
```

- `--harness oracle` applies the reference solutions instead of a model (no endpoint needed).
- `--task 001 --reps 1` runs one task once; `--api-key-env NAME` names the variable holding the key;
  `--native-tools` gives `fm-cli` native tool calls; `--timeout` is seconds per run (default 600).
- `fm-cli` runs through `cargo run --release -p fm-cli` unless `--fm-cli "<command>"` points at a
  built binary. Tokens, model calls, tool calls and approvals come from its `--json` report and
  trajectory.
- `sendril` (task 0543) runs `sendril run --json --allow-edits --allow-exec --auto-approve` in the
  task folder, through `cargo run --release --manifest-path packaging/sendril/Cargo.toml` unless
  `--sendril "<command>"` points at a built binary; it runs commands in the OS sandbox by default (Seatbelt on macOS, bubblewrap on Linux; `--unsandboxed` opts out), so the temporary task
  folder is the only boundary. Its report and trajectory are read like `fm-cli`'s. The person's
  `config.toml` is ignored (`SENDRIL_CONFIG` points at a file that does not exist).
- `gptme` and `mcode` run from command templates (`--gptme-cmd`, `--mcode-cmd`; `{prompt}`,
  `{model}`, `{endpoint}` are filled in) because their flags change between versions. Their tokens
  come from a best-effort parse of the output and are `n/a` where it says nothing; tool calls and
  approvals are `n/a` for them. The versions are recorded in every result line.
- Results append to `bench-results/results.jsonl` (git-ignored); the report is committed.
- Use `--label` to name a build (for example the task whose effect is measured), so one results
  file can hold the reruns after 0463, 0465, 0467 and 0468.
