#!/usr/bin/env node
// Runs the agent benchmark (task 0474): harness x task x repetition, each in a fresh copy of the
// task's workspace, checked by the task's `check.sh`, one JSON line per run in results.jsonl.
//
//   node scripts/agent-bench/run.mjs --harness fm-cli --task 001 --reps 1 \
//     --endpoint http://127.0.0.1:1234/v1 --model qwen3-30b
//   node scripts/agent-bench/run.mjs --harness oracle          # proves every check can pass
import { appendFileSync, mkdirSync, rmSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { parseArgs } from 'node:util';

import {
  freshWorkspace,
  HARNESSES,
  harnessVersion,
  listTasks,
  repoRoot,
  runCheck,
} from './lib.mjs';

const { values } = parseArgs({
  options: {
    harness: { type: 'string', multiple: true },
    task: { type: 'string', multiple: true },
    reps: { type: 'string', default: '3' },
    endpoint: { type: 'string' },
    model: { type: 'string' },
    'api-key-env': { type: 'string' },
    'native-tools': { type: 'boolean', default: false },
    timeout: { type: 'string', default: '600' },
    out: { type: 'string', default: 'bench-results/results.jsonl' },
    label: { type: 'string' },
    'fm-cli': { type: 'string' },
    sendril: { type: 'string' },
    'gptme-cmd': { type: 'string' },
    'mcode-cmd': { type: 'string' },
    keep: { type: 'boolean', default: false },
  },
});

const harnesses = values.harness ?? ['fm-cli'];
for (const name of harnesses) {
  if (!HARNESSES[name]) {
    console.error(`unknown harness ${name}; one of ${Object.keys(HARNESSES).join(', ')}`);
    process.exit(2);
  }
}
if (harnesses.some((name) => name !== 'oracle') && !(values.endpoint && values.model)) {
  console.error(
    '--endpoint and --model are required (one OpenAI-compatible endpoint for every harness)',
  );
  process.exit(2);
}
const split = (text, fallback) => (text ? text.split(' ').filter(Boolean) : fallback);
const settings = {
  endpoint: values.endpoint,
  model: values.model,
  apiKeyEnv: values['api-key-env'],
  nativeTools: values['native-tools'],
  timeoutMs: Number(values.timeout) * 1000,
  fmCli: split(values['fm-cli'], ['cargo', 'run', '--quiet', '--release', '-p', 'fm-cli', '--']),
  sendril: split(values.sendril, [
    'cargo',
    'run',
    '--quiet',
    '--release',
    '--manifest-path',
    'packaging/sendril/Cargo.toml',
    '--',
  ]),
  gptmeCmd: split(values['gptme-cmd'], [
    'gptme',
    '--non-interactive',
    '--model',
    'openai/{model}',
    '{prompt}',
  ]),
  mcodeCmd: split(values['mcode-cmd'], ['mcode', 'exec', '{prompt}']),
};
const wanted = values.task;
const tasks = listTasks().filter(
  (task) => !wanted || wanted.some((id) => task.id === id.padStart(3, '0')),
);
if (tasks.length === 0) {
  console.error('no task matches');
  process.exit(2);
}
const out = resolve(repoRoot, values.out);
mkdirSync(dirname(out), { recursive: true });
const reps = Number(values.reps);

for (const harness of harnesses) {
  const version = await harnessVersion(harness, settings);
  for (const task of tasks) {
    for (let rep = 1; rep <= reps; rep += 1) {
      const folder = freshWorkspace(task);
      const { result, wallMs } = await HARNESSES[harness](settings, task, folder);
      const passed = await runCheck(task, folder);
      const line = {
        harness,
        version,
        label: values.label ?? null,
        model: settings.model ?? null,
        task: task.id,
        name: task.name,
        rep,
        passed,
        wallMs,
        ...result,
      };
      appendFileSync(out, `${JSON.stringify(line)}\n`);
      console.log(
        `${harness} ${task.id} #${rep}: ${passed ? 'pass' : 'FAIL'} (${(wallMs / 1000).toFixed(1)} s)`,
      );
      if (!values.keep) rmSync(folder, { recursive: true, force: true });
    }
  }
}
