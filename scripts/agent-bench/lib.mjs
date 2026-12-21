// Shared pieces of the agent benchmark (task 0474): task discovery, fresh workspaces, checks,
// harness adapters and the parsers that turn a harness's output into numbers.
import { spawn } from 'node:child_process';
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const repoRoot = dirname(dirname(dirname(fileURLToPath(import.meta.url))));
export const tasksRoot = join(repoRoot, 'fixtures', 'agent-bench', 'tasks');

/** All tasks, sorted by folder name: `{ id, name, dir, prompt }`. */
export function listTasks(root = tasksRoot) {
  return readdirSync(root, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() && /^\d{3}-/.test(entry.name))
    .map((entry) => {
      const dir = join(root, entry.name);
      return {
        id: entry.name.slice(0, 3),
        name: entry.name.slice(4),
        dir,
        prompt: readFileSync(join(dir, 'task.md'), 'utf8').trim(),
      };
    })
    .sort((a, b) => a.id.localeCompare(b.id));
}

/** A fresh copy of a task's starting files. */
export function freshWorkspace(task) {
  const folder = mkdtempSync(join(tmpdir(), `agent-bench-${task.id}-`));
  cpSync(join(task.dir, 'workspace'), folder, { recursive: true });
  return folder;
}

/** Most output kept of a command, per stream: the end, where a report is printed. */
export const MAX_CAPTURE = 4 * 1024 * 1024;

/** `text` plus `chunk`, keeping at most the last `MAX_CAPTURE` characters. */
export function appendCapped(text, chunk) {
  const joined = text + chunk;
  return joined.length > MAX_CAPTURE ? joined.slice(-MAX_CAPTURE) : joined;
}

/** Ends a child and everything it started: its process group where there is one. */
function killTree(child) {
  try {
    if (process.platform === 'win32') child.kill('SIGKILL');
    else process.kill(-child.pid, 'SIGKILL');
  } catch {
    child.kill('SIGKILL');
  }
}

/** Runs a command, collecting its output; never rejects (a failure to start is a result). */
export function run(command, args, { cwd, env, timeoutMs = 600_000 } = {}) {
  return new Promise((resolve) => {
    const started = Date.now();
    let stdout = '';
    let stderr = '';
    let timedOut = false;
    let child;
    try {
      child = spawn(command, args, {
        cwd,
        env: { ...process.env, ...env },
        stdio: ['ignore', 'pipe', 'pipe'],
        // Its own process group, so a timeout can end what a harness started as well.
        detached: process.platform !== 'win32',
      });
    } catch (error) {
      resolve({ code: null, stdout, stderr: String(error), timedOut, wallMs: 0 });
      return;
    }
    const timer = setTimeout(() => {
      timedOut = true;
      killTree(child);
    }, timeoutMs);
    child.stdout.on('data', (chunk) => (stdout = appendCapped(stdout, chunk)));
    child.stderr.on('data', (chunk) => (stderr = appendCapped(stderr, chunk)));
    child.on('error', (error) => {
      clearTimeout(timer);
      resolve({
        code: null,
        stdout,
        stderr: stderr + String(error),
        timedOut,
        wallMs: Date.now() - started,
      });
    });
    child.on('close', (code) => {
      clearTimeout(timer);
      resolve({ code, stdout, stderr, timedOut, wallMs: Date.now() - started });
    });
  });
}

/** Whether the task's `check.sh` passes in the folder. */
export async function runCheck(task, folder) {
  const result = await run('sh', [join(task.dir, 'check.sh')], { cwd: folder, timeoutMs: 60_000 });
  return result.code === 0;
}

/** The oracle: applies the task's reference solution, to prove each check can pass. */
export async function applySolution(task, folder) {
  return run('sh', [join(task.dir, 'solution.sh')], { cwd: folder, timeoutMs: 60_000 });
}

/** What `fm-cli agent --json` and its trajectory say about a run. */
export function parseFmCli(stdout, trajectoryText = '') {
  let json = null;
  try {
    json = JSON.parse(stdout.trim().split('\n').filter(Boolean).at(-1) ?? '');
  } catch {
    // not JSON: the run failed before printing a report
  }
  const events = trajectoryText
    .split('\n')
    .filter(Boolean)
    .flatMap((line) => {
      try {
        return [JSON.parse(line)];
      } catch {
        return [];
      }
    });
  const count = (type) => events.filter((event) => event.type === type).length;
  return {
    finished: json?.ok === true,
    inputTokens: json?.usage?.input ?? null,
    outputTokens: json?.usage?.output ?? null,
    cachedTokens: json?.usage?.cached ?? null,
    modelCalls: events.length ? count('model') : null,
    toolCalls: events.length ? count('call') : null,
    approvals: events.length ? count('approval') : null,
    error: json?.error ?? (json ? null : 'no report printed'),
  };
}

/** Best-effort token counts from another harness's text output; `null` where it says nothing. */
export function parseLooseTokens(text) {
  const find = (pattern) => {
    const match = pattern.exec(text);
    return match ? Number(match[1].replaceAll(/[,_]/g, '')) : null;
  };
  return {
    inputTokens: find(/input[ _-]?tokens?\D{0,6}([\d,_]+)/i) ?? find(/([\d,_]+)\s+input tokens?/i),
    outputTokens:
      find(/output[ _-]?tokens?\D{0,6}([\d,_]+)/i) ?? find(/([\d,_]+)\s+output tokens?/i),
    cachedTokens: find(/cache[d]?[ _-]?(?:read[ _-]?)?tokens?\D{0,6}([\d,_]+)/i),
  };
}

const EMPTY = {
  finished: false,
  inputTokens: null,
  outputTokens: null,
  cachedTokens: null,
  modelCalls: null,
  toolCalls: null,
  approvals: null,
  error: null,
};

/**
 * The harnesses. Each takes the run's settings and the task folder and returns
 * `{ result, wallMs, version }`; `result` has the fields of `EMPTY`.
 * `sendril` is `sendril run --json`, read like `fm-cli agent --json`. `gptme` and `mcode` are driven through command templates (`{prompt}`, `{model}`, `{endpoint}`)
 * because their flags differ between versions; override them with `--gptme-cmd` / `--mcode-cmd`.
 */
export const HARNESSES = {
  async 'fm-cli'(settings, task, folder) {
    // The trajectory and the settings folder live in one scratch folder that goes with the run.
    const scratch = mkdtempSync(join(tmpdir(), `agent-bench-${task.id}-scratch-`));
    try {
      return await runFmCli(settings, task, folder, scratch);
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  },
  async sendril(settings, task, folder) {
    const scratch = mkdtempSync(join(tmpdir(), `agent-bench-${task.id}-scratch-`));
    try {
      return await runSendril(settings, task, folder, scratch);
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  },
  async gptme(settings, task, folder) {
    return templated(settings.gptmeCmd, settings, task, folder);
  },
  async mcode(settings, task, folder) {
    return templated(settings.mcodeCmd, settings, task, folder);
  },
  /** Not a harness: applies each task's reference solution, to prove the checks. */
  async oracle(_settings, task, folder) {
    const out = await applySolution(task, folder);
    return {
      result: {
        ...EMPTY,
        finished: out.code === 0,
        error: out.code === 0 ? null : out.stderr.trim(),
      },
      wallMs: out.wallMs,
    };
  },
};

/** One `fm-cli agent` run of a task; `scratch` holds its trajectory and settings folder. */
async function runFmCli(settings, task, folder, scratch) {
  const trajectory = join(scratch, 'trajectory.jsonl');
  mkdirSync(join(scratch, 'config'));
  const args = [
    'agent',
    '--folder',
    folder,
    '--prompt',
    task.prompt,
    '--endpoint',
    settings.endpoint,
    '--model',
    settings.model,
    '--allow-edits',
    '--allow-exec',
    '--auto-approve',
    '--json',
    '--timeout',
    String(Math.floor(settings.timeoutMs / 1000)),
    '--trajectory',
    trajectory,
    '--config-dir',
    join(scratch, 'config'),
  ];
  if (settings.apiKeyEnv) args.push('--api-key-env', settings.apiKeyEnv);
  if (settings.nativeTools) args.push('--native-tools');
  const [command, ...base] = settings.fmCli;
  const out = await run(command, [...base, ...args], {
    cwd: repoRoot,
    timeoutMs: settings.timeoutMs + 30_000,
  });
  const text = existsSync(trajectory) ? readFileSync(trajectory, 'utf8') : '';
  const parsed = parseFmCli(out.stdout, text);
  return {
    result: { ...EMPTY, ...parsed, error: out.timedOut ? 'timeout' : parsed.error },
    wallMs: out.wallMs,
  };
}

/**
 * The arguments of one `sendril run` of a task in `folder`: edits and commands allowed and
 * approved, a JSON report on stdout and a trajectory in `trajectory`. Commands run in sendril's
 * OS sandbox (writes only in the task folder and the temp folder, no network), so a task that
 * must download something fails here, and on a computer without a sandbox (Windows, Linux
 * without bubblewrap) `sendril` refuses `--allow-exec`; `--unsandboxed` would make the task's
 * temporary folder the only boundary, as for `fm-cli`.
 */
export function sendrilArgs(settings, task, folder, trajectory) {
  const args = [
    'run',
    task.prompt,
    '--workspace',
    folder,
    '--base-url',
    settings.endpoint,
    '--model',
    settings.model,
    settings.nativeTools ? '--native-tools' : '--text-tools',
    '--allow-edits',
    '--allow-exec',
    '--auto-approve',
    '--json',
    '--timeout',
    String(Math.floor(settings.timeoutMs / 1000)),
    '--trajectory',
    trajectory,
  ];
  if (settings.apiKeyEnv) args.push('--api-key-env', settings.apiKeyEnv);
  return args;
}

/** One `sendril run` of a task; `scratch` holds its trajectory and an empty config file path. */
async function runSendril(settings, task, folder, scratch) {
  const trajectory = join(scratch, 'trajectory.jsonl');
  const [command, ...base] = settings.sendril;
  const out = await run(command, [...base, ...sendrilArgs(settings, task, folder, trajectory)], {
    cwd: repoRoot,
    // The person's own config file must not change what is measured.
    // Nor may the person's own skills: an empty home keeps the prompt as small as fm-cli's.
    env: { SENDRIL_CONFIG: join(scratch, 'none.toml'), HOME: scratch },
    timeoutMs: settings.timeoutMs + 30_000,
  });
  const text = existsSync(trajectory) ? readFileSync(trajectory, 'utf8') : '';
  const parsed = parseFmCli(out.stdout, text);
  return {
    result: { ...EMPTY, ...parsed, error: out.timedOut ? 'timeout' : parsed.error },
    wallMs: out.wallMs,
  };
}

async function templated(template, settings, task, folder) {
  const fill = (part) =>
    part
      .replaceAll('{prompt}', task.prompt)
      .replaceAll('{model}', settings.model ?? '')
      .replaceAll('{endpoint}', settings.endpoint ?? '');
  const [command, ...args] = template.map(fill);
  const env = {
    OPENAI_BASE_URL: settings.endpoint ?? '',
    OPENAI_API_BASE: settings.endpoint ?? '',
    ...(settings.apiKeyEnv && process.env[settings.apiKeyEnv]
      ? { OPENAI_API_KEY: process.env[settings.apiKeyEnv] }
      : {}),
  };
  const out = await run(command, args, { cwd: folder, env, timeoutMs: settings.timeoutMs });
  return {
    result: {
      ...EMPTY,
      finished: out.code === 0 && !out.timedOut,
      ...parseLooseTokens(`${out.stdout}\n${out.stderr}`),
      error: out.timedOut ? 'timeout' : out.code === 0 ? null : `exit ${out.code}`,
    },
    wallMs: out.wallMs,
  };
}

/** The version a harness reports, recorded with every result. */
export async function harnessVersion(name, settings) {
  const commands = {
    'fm-cli': [...settings.fmCli, '--version'],
    sendril: [...settings.sendril, '--version'],
    gptme: ['gptme', '--version'],
    mcode: ['mcode', '--version'],
    oracle: null,
  };
  const command = commands[name];
  if (!command) return 'n/a';
  const out = await run(command[0], command.slice(1), { cwd: repoRoot, timeoutMs: 120_000 });
  return (out.stdout || out.stderr).trim().split('\n').at(-1) || 'unknown';
}
