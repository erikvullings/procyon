#!/usr/bin/env node
// Turns results.jsonl into the Markdown report of task 0474. Every number is a sum or mean of
// fields in the file; nothing is estimated here.
import { readFileSync, writeFileSync } from 'node:fs';
import { parseArgs } from 'node:util';

/** The rows of a results file. */
export function readResults(text) {
  return text
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

const mean = (values) => (values.length ? values.reduce((a, b) => a + b, 0) / values.length : null);
const known = (rows, key) =>
  rows.map((row) => row[key]).filter((value) => typeof value === 'number');
const cell = (value, digits = 0) => (value === null ? 'n/a' : value.toFixed(digits));

/** Harnesses whose reported input leaves the cached tokens out (they come as a separate figure). */
const INPUT_WITHOUT_CACHED = new Set(['mcode']);

/**
 * The prompt tokens of a run, cached ones included, so harnesses compare: `fm-cli` and `sendril`
 * report them that way; `mcode` reports its input and its cache reads apart.
 */
function promptTokens(row) {
  const { inputTokens, cachedTokens } = row;
  if (typeof inputTokens !== 'number') return null;
  return INPUT_WITHOUT_CACHED.has(row.harness) && typeof cachedTokens === 'number'
    ? inputTokens + cachedTokens
    : inputTokens;
}

/** One row per harness, model and label: the figures the task asks for. */
export function summarise(rows) {
  const groups = new Map();
  for (const row of rows) {
    const key = JSON.stringify([row.harness, row.version, row.model, row.label]);
    groups.set(key, [...(groups.get(key) ?? []), row]);
  }
  return [...groups.entries()].map(([key, group]) => {
    const [harness, version, model, label] = JSON.parse(key);
    const passed = group.filter((row) => row.passed).length;
    return {
      harness,
      version,
      model,
      label,
      runs: group.length,
      passed,
      successRate: passed / group.length,
      inputTokens: mean(group.map(promptTokens).filter((value) => value !== null)),
      outputTokens: mean(known(group, 'outputTokens')),
      cachedTokens: mean(known(group, 'cachedTokens')),
      modelCalls: mean(known(group, 'modelCalls')),
      toolCalls: mean(known(group, 'toolCalls')),
      approvals: mean(known(group, 'approvals')),
      wallSeconds: mean(group.map((row) => row.wallMs / 1000)),
    };
  });
}

/** The Markdown of a report. */
export function render(rows, date) {
  const summary = summarise(rows);
  const lines = [
    `# Agent benchmark ${date}`,
    '',
    `${rows.length} runs from \`results.jsonl\`. Success is the task's own \`check.sh\`; token, call and`,
    'approval figures are means per run over the runs that reported them (`n/a`: the harness reports',
    'nothing parseable). Input is every prompt token the model read, cached ones included (mcode',
    'reports its cache reads apart; they are added); Cached is the part of it read from the cache.',
    'Wall time is the harness run alone.',
    '',
    '| Harness | Version | Model | Label | Runs | Success | Input | Output | Cached | Model calls | Tool calls | Approvals | Wall s |',
    '|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|',
    ...summary.map((s) =>
      [
        s.harness,
        s.version,
        s.model ?? 'n/a',
        s.label ?? '',
        s.runs,
        `${(s.successRate * 100).toFixed(0)} % (${s.passed}/${s.runs})`,
        cell(s.inputTokens),
        cell(s.outputTokens),
        cell(s.cachedTokens),
        cell(s.modelCalls, 1),
        cell(s.toolCalls, 1),
        cell(s.approvals, 1),
        cell(s.wallSeconds, 1),
      ]
        .join(' | ')
        .replace(/^/, '| ')
        .replace(/$/, ' |'),
    ),
    '',
    '## Success per task',
    '',
  ];
  const harnessKeys = [
    ...new Set(rows.map((row) => `${row.harness}${row.label ? ` (${row.label})` : ''}`)),
  ];
  lines.push(
    `| Task | ${harnessKeys.join(' | ')} |`,
    `|---|${harnessKeys.map(() => '---:').join('|')}|`,
  );
  for (const task of [...new Set(rows.map((row) => `${row.task} ${row.name}`))].sort()) {
    const cells = harnessKeys.map((key) => {
      const group = rows.filter(
        (row) =>
          `${row.task} ${row.name}` === task &&
          `${row.harness}${row.label ? ` (${row.label})` : ''}` === key,
      );
      return group.length ? `${group.filter((row) => row.passed).length}/${group.length}` : '';
    });
    lines.push(`| ${task} | ${cells.join(' | ')} |`);
  }
  return `${lines.join('\n')}\n`;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const { values } = parseArgs({
    options: {
      in: { type: 'string', default: 'bench-results/results.jsonl' },
      out: { type: 'string' },
    },
  });
  const date = new Date().toISOString().slice(0, 10);
  const markdown = render(readResults(readFileSync(values.in, 'utf8')), date);
  const target = values.out ?? `docs/evaluations/agent-bench-${date}.md`;
  writeFileSync(target, markdown);
  console.log(`wrote ${target}`);
}
