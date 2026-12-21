// Tests of the agent benchmark (task 0474): every task's check fails on the starting files and
// passes after its reference solution, and the parsers and report read what the runner writes.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  appendCapped,
  applySolution,
  freshWorkspace,
  listTasks,
  MAX_CAPTURE,
  parseFmCli,
  parseLooseTokens,
  run,
  runCheck,
  sendrilArgs,
} from './agent-bench/lib.mjs';
import { readResults, render, summarise } from './agent-bench/report.mjs';

test('there are at least 20 tasks with a prompt each', () => {
  const tasks = listTasks();
  assert.ok(tasks.length >= 20, `${tasks.length} tasks`);
  for (const task of tasks) assert.ok(task.prompt.length > 20, task.id);
});

for (const task of listTasks()) {
  test(`task ${task.id} ${task.name}: check fails untouched and passes after the reference solution`, async () => {
    const folder = freshWorkspace(task);
    assert.equal(await runCheck(task, folder), false, 'check passes without any work');
    const solved = await applySolution(task, folder);
    assert.equal(solved.code, 0, solved.stderr);
    assert.equal(await runCheck(task, folder), true, 'check fails after the reference solution');
  });
}

test('fm-cli output and trajectory give tokens and counts', () => {
  const stdout = `${JSON.stringify({ ok: true, usage: { input: 1200, output: 90, cached: 800 }, wall_ms: 5000 })}\n`;
  const trajectory = ['model', 'call', 'call', 'model', 'approval']
    .map((type) => JSON.stringify({ type }))
    .join('\n');
  assert.deepEqual(parseFmCli(stdout, trajectory), {
    finished: true,
    inputTokens: 1200,
    outputTokens: 90,
    cachedTokens: 800,
    modelCalls: 2,
    toolCalls: 2,
    approvals: 1,
    error: null,
  });
  assert.equal(parseFmCli('boom', '').error, 'no report printed');
});

test('loose token parsing finds what is there and nulls the rest', () => {
  assert.deepEqual(parseLooseTokens('Input tokens: 1,234\nOutput tokens: 56'), {
    inputTokens: 1234,
    outputTokens: 56,
    cachedTokens: null,
  });
  assert.deepEqual(parseLooseTokens('nothing here'), {
    inputTokens: null,
    outputTokens: null,
    cachedTokens: null,
  });
});

test('the report sums what the results file holds', () => {
  const rows = readResults(
    [
      {
        harness: 'fm-cli',
        version: 'v1',
        model: 'm',
        label: null,
        task: '001',
        name: 'a',
        passed: true,
        wallMs: 2000,
        inputTokens: 100,
        outputTokens: 10,
        cachedTokens: 50,
        modelCalls: 2,
        toolCalls: 1,
        approvals: 0,
      },
      {
        harness: 'fm-cli',
        version: 'v1',
        model: 'm',
        label: null,
        task: '001',
        name: 'a',
        passed: false,
        wallMs: 4000,
        inputTokens: 300,
        outputTokens: 30,
        cachedTokens: null,
        modelCalls: 4,
        toolCalls: 3,
        approvals: 0,
      },
    ]
      .map((row) => JSON.stringify(row))
      .join('\n'),
  );
  const [row] = summarise(rows);
  assert.equal(row.successRate, 0.5);
  assert.equal(row.inputTokens, 200);
  assert.equal(row.cachedTokens, 50);
  assert.equal(row.wallSeconds, 3);
  const markdown = render(rows, '2026-12-21');
  assert.match(markdown, /50 % \(1\/2\)/);
  assert.match(markdown, /\| 001 a \| 1\/2 \|/);
});

test('input counts every prompt token, cached ones included, whatever the harness reports', () => {
  const row = (harness, input, cached) => ({
    harness,
    version: 'v',
    model: 'm',
    label: harness,
    task: '001',
    name: 'a',
    passed: true,
    wallMs: 1000,
    inputTokens: input,
    outputTokens: 10,
    cachedTokens: cached,
  });
  // fm-cli and sendril report the cached tokens inside their input; mcode next to it.
  const rows = [row('fm-cli', 1000, 900), row('sendril', 1000, 900), row('mcode', 100, 900)];
  const byHarness = Object.fromEntries(summarise(rows).map((s) => [s.harness, s]));
  assert.equal(byHarness['fm-cli'].inputTokens, 1000);
  assert.equal(byHarness.sendril.inputTokens, 1000);
  assert.equal(byHarness.mcode.inputTokens, 1000);
  assert.equal(byHarness.mcode.cachedTokens, 900);
  // Nothing to add when mcode reports no cached figure.
  assert.equal(summarise([row('mcode', 100, null)])[0].inputTokens, 100);
});

test('captured output keeps the end, where a report is printed, within a bound', () => {
  const big = 'x'.repeat(MAX_CAPTURE + 10);
  const kept = appendCapped(big, '{"ok":true}');
  assert.equal(kept.length, MAX_CAPTURE);
  assert.ok(kept.endsWith('{"ok":true}'));
});

test('a timeout ends the grandchildren a harness started, not only the child', async () => {
  const started = Date.now();
  // `sleep` holds the output pipes open, so the run only ends once it is killed too.
  const result = await run('sh', ['-c', 'sleep 30 & wait'], { timeoutMs: 300 });
  assert.equal(result.timedOut, true);
  assert.ok(Date.now() - started < 10_000, 'the run ended with the timeout');
});

test('sendril is started read-write in the task folder, with a JSON report and a trajectory', () => {
  const settings = {
    endpoint: 'http://127.0.0.1:8001/v1',
    model: 'm',
    nativeTools: true,
    timeoutMs: 90_000,
    apiKeyEnv: 'KEY',
  };
  const args = sendrilArgs(settings, { prompt: 'do it' }, '/w', '/t.jsonl');
  assert.deepEqual(args.slice(0, 4), ['run', 'do it', '--workspace', '/w']);
  for (const flag of [
    '--native-tools',
    '--allow-edits',
    '--allow-exec',
    '--auto-approve',
    '--json',
  ]) {
    assert.ok(args.includes(flag), flag);
  }
  assert.equal(args[args.indexOf('--timeout') + 1], '90');
  assert.equal(args[args.indexOf('--trajectory') + 1], '/t.jsonl');
  assert.equal(args[args.indexOf('--api-key-env') + 1], 'KEY');
  assert.ok(
    sendrilArgs({ ...settings, nativeTools: false }, { prompt: 'p' }, '/w', '/t').includes(
      '--text-tools',
    ),
  );
});
