#!/bin/sh
# Manual smoke test of `sendril` history compaction (task 0543) against a running endpoint.
# It starts nothing: bring up oMLX (default) or Ollama yourself.
#
#   scripts/smoke-sendril-compaction.sh
#   BASE_URL=http://127.0.0.1:11434/v1 MODEL=qwen3:14b NATIVE= scripts/smoke-sendril-compaction.sh
#
# Copies a benchmark task's workspace to a temp folder, runs `sendril run` with a deliberately
# small --context-window, then runs the task's check. Exit 0 = the run answered, compacted at
# least once and the check passed. Commands run in the OS sandbox of the CLI (--allow-exec).
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BASE_URL=${BASE_URL:-http://127.0.0.1:8001/v1}
MODEL=${MODEL:-Muse-Glimmer-30B-oQ4e}
NATIVE=${NATIVE---native-tools}     # set NATIVE= (empty) for the text protocol
WINDOW=${WINDOW:-4096}
TASK=${TASK:-004-refactor-function-across-files}
DIR="$ROOT/fixtures/agent-bench/tasks/$TASK"
[ -d "$DIR" ] || { echo "no such task: $DIR" >&2; exit 2; }

cargo build -q --manifest-path "$ROOT/packaging/sendril/Cargo.toml"
BIN="$ROOT/packaging/sendril/target/debug/sendril"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/sendril-smoke.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
mkdir "$WORK/workspace"
cp -R "$DIR/workspace/." "$WORK/workspace/"

cd "$WORK/workspace"
# shellcheck disable=SC2086  # $NATIVE is a flag or nothing
"$BIN" run "$(cat "$DIR/task.md")" --base-url "$BASE_URL" --model "$MODEL" $NATIVE \
  --allow-edits --allow-exec --auto-approve --context-window "$WINDOW" --timeout 900 \
  --json --trajectory "$WORK/trajectory.jsonl" >"$WORK/report.json" 2>"$WORK/stderr.txt" || true
cat "$WORK/stderr.txt"
cat "$WORK/report.json"; echo
grep -q '"ok":true' "$WORK/report.json" || { echo "FAIL: the run did not answer" >&2; exit 1; }
grep -q '"compactions":[1-9]' "$WORK/report.json" || { echo "FAIL: no compaction happened (try a smaller WINDOW)" >&2; exit 1; }
grep -q '"type":"compaction"' "$WORK/trajectory.jsonl" || { echo "FAIL: not in the trajectory" >&2; exit 1; }
sh "$DIR/check.sh" || { echo "FAIL: the task's check failed" >&2; exit 1; }
echo "PASS: compacted and the task check passed"
