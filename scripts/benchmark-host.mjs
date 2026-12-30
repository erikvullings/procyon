#!/usr/bin/env node
// End-to-end timings of the http host (task 0440). Build first:
//   cargo build --release -p fm-server -p fm-cli
//   node scripts/benchmark-host.mjs [--runs 3] [--large-gib 4]
// Everything it writes is under one temporary directory, removed at the end. Trash is not measured:
// it would fill the user's own Trash.
import { execFile, spawn } from 'node:child_process';
import { randomFillSync, randomUUID } from 'node:crypto';
import { createWriteStream } from 'node:fs';
import { mkdir, mkdtemp, readdir, rm } from 'node:fs/promises';
import { createServer } from 'node:net';
import { cpus, platform, release, tmpdir, totalmem } from 'node:os';
import { join } from 'node:path';
import { performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';
import { parseArgs, promisify } from 'node:util';

const run = promisify(execFile);
const { values } = parseArgs({
  options: {
    runs: { type: 'string', default: '3' },
    'large-gib': { type: 'string', default: '4' },
  },
});
const RUNS = Number(values.runs);
const LARGE_GIB = Number(values['large-gib']);
const exe = (name) => join('target', 'release', platform() === 'win32' ? `${name}.exe` : name);
const location = (path) => ({ providerId: 'local', uri: pathToFileURL(path).href });
const median = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)];
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const freePort = () =>
  new Promise((resolve) => {
    const server = createServer().listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });

const root = await mkdtemp(join(tmpdir(), 'procyon-benchmark-'));
const port = await freePort();
const base = `http://127.0.0.1:${port}/api/v1`;
let server;
const startServer = async () => {
  server = spawn(
    exe('fm-server'),
    [
      '--dev-mode-auth-disabled',
      '--max-mutations-per-second',
      '1000000',
      '--data-dir',
      join(root, 'data'),
      '--port',
      String(port),
    ],
    { stdio: 'ignore' },
  );
  server.on('error', (error) => {
    console.error(`cannot start ${exe('fm-server')}: ${error.message}`);
  });
  for (let attempt = 0; ; attempt += 1) {
    try {
      await api('/operations');
      return;
    } catch (error) {
      if (attempt > 100) throw error;
      await sleep(100);
    }
  }
};
const stopServer = async () => {
  if (server === undefined || server.exitCode !== null || server.signalCode !== null) return;
  const exited = new Promise((resolve) => server.once('exit', resolve));
  server.kill();
  await exited;
};
const cleanUp = async () => {
  await stopServer();
  await rm(root, { recursive: true, force: true });
};
// An interrupted run must not leave gigabytes or an unauthenticated server behind.
for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
  process.on(signal, () => void cleanUp().finally(() => process.exit(1)));
}

async function api(path, body) {
  const response = await fetch(`${base}${path}`, {
    method: body === undefined ? 'GET' : 'POST',
    // The browser client sends it with every change; the server refuses changes without it.
    headers: { 'content-type': 'application/json', origin: `http://127.0.0.1:${port}` },
    ...(body === undefined ? {} : { body: JSON.stringify(body) }),
  });
  if (!response.ok) throw new Error(`${path}: ${response.status} ${await response.text()}`);
  return response.json();
}

async function list(directory) {
  const request = {
    workspaceId: randomUUID(),
    paneId: randomUUID(),
    requestId: randomUUID(),
    location: location(directory),
    sort: [],
    showHidden: true,
    foldersFirst: true,
  };
  const started = performance.now();
  let firstPage;
  let count = 0;
  let continuationToken;
  for (;;) {
    const page = await api('/directories/list', { ...request, continuationToken });
    firstPage ??= performance.now() - started;
    count += page.entries.length;
    if (!page.hasMore) break;
    continuationToken = page.continuationToken;
  }
  return { firstPage, all: performance.now() - started, count };
}

async function copy(source, destination) {
  await mkdir(destination, { recursive: true });
  const started = performance.now();
  const accepted = await api('/operations', {
    type: 'copy',
    sources: [location(source)],
    destination: location(destination),
    conflictPolicy: 'overwrite',
  });
  const id = accepted.operationId ?? accepted.id;
  for (;;) {
    if (performance.now() - started > 600_000) throw new Error('copy did not finish');
    const { state } = await api(`/operations/${id}`);
    if (state === 'completed') return performance.now() - started;
    if (['failed', 'cancelled', 'completedWithWarnings', 'interrupted'].includes(state)) {
      throw new Error(`copy ${state}`);
    }
    await sleep(20);
  }
}

async function nativeCopy(source, destination) {
  await mkdir(destination, { recursive: true });
  const started = performance.now();
  if (platform() === 'win32') {
    await run('robocopy', [source, destination, '/E']).catch((error) => {
      if (error.code >= 8) throw error;
    });
  } else {
    await run('cp', ['-R', source, destination]);
  }
  return performance.now() - started;
}

async function search(directory, name, expected) {
  const workspaceId = randomUUID();
  const started = performance.now();
  const { location: results } = await api('/search', {
    workspaceId,
    roots: [location(directory)],
    query: name,
  });
  for (;;) {
    const page = await api('/directories/list', {
      workspaceId,
      paneId: randomUUID(),
      requestId: randomUUID(),
      location: results,
      sort: [],
      showHidden: true,
      foldersFirst: false,
    });
    if (page.entries.length >= expected) return performance.now() - started;
    if (performance.now() - started > 120_000) throw new Error('search did not finish');
    await sleep(10);
  }
}

const rssMib = async () => {
  if (platform() === 'win32') return Number.NaN;
  const { stdout } = await run('ps', ['-o', 'rss=', '-p', String(server.pid)]);
  return Number(stdout.trim()) / 1024;
};

async function largeFile(path, gib) {
  const chunk = randomFillSync(Buffer.alloc(8 * 1024 * 1024));
  const stream = createWriteStream(path);
  for (let written = 0; written < gib * 1024; written += 8) {
    if (!stream.write(chunk)) await new Promise((resolve) => stream.once('drain', resolve));
  }
  await new Promise((resolve, reject) => stream.end(resolve).once('error', reject));
}

const results = [];
const record = (scenario, procyon, native) => results.push({ scenario, procyon, native });
const ms = (value) => `${Math.round(value)} ms`;

try {
  const cli = (...args) => run(exe('fm-cli'), ['fixture', ...args]);
  for (const count of ['1000', '10000', '100000']) {
    await cli('flat-directory', count, '--target', root);
    // fm-cli pads the folder name to six digits.
    const directory = join(root, `${count.padStart(6, '0')}-entries`);
    // A fresh server: it keeps a listing per pane, which would count towards the memory.
    await stopServer();
    await startServer();
    const timings = [];
    for (let i = 0; i < RUNS; i += 1) {
      timings.push(await list(directory));
      if (i === 0 && count === '100000') {
        record('server memory after listing 100k', `${Math.round(await rssMib())} MiB`);
      }
    }
    record(
      `list ${count} entries: first page / all`,
      `${ms(median(timings.map((t) => t.firstPage)))} / ${ms(median(timings.map((t) => t.all)))}`,
    );
  }

  const small = join(root, 'small');
  await cli('small-files', '--target', small);
  const big = join(root, 'big');
  await mkdir(big);
  await largeFile(join(big, 'large.bin'), LARGE_GIB);
  for (const [name, source] of [
    [
      `copy ${
        (await readdir(small, { recursive: true, withFileTypes: true })).filter((entry) =>
          entry.isFile(),
        ).length
      } small files`,
      small,
    ],
    [`copy one ${LARGE_GIB} GiB file`, big],
  ]) {
    const ours = [];
    const theirs = [];
    for (let i = 0; i < RUNS; i += 1) {
      ours.push(await copy(source, join(root, 'out', 'procyon')));
      await rm(join(root, 'out'), { recursive: true, force: true });
      theirs.push(await nativeCopy(source, join(root, 'out', 'native')));
      await rm(join(root, 'out'), { recursive: true, force: true });
    }
    record(name, ms(median(ours)), ms(median(theirs)));
  }

  const tree = join(root, '100000-entries');
  const needle = (await readdir(tree))[0];
  const timings = [];
  for (let i = 0; i < RUNS; i += 1) timings.push(await search(tree, needle, 1));
  record('name search over 100k entries (one match, whole folder)', ms(median(timings)));

  console.log(
    `${platform()} ${release()}, ${cpus()[0].model}, ${Math.round(totalmem() / 2 ** 30)} GiB; median of ${RUNS}\n`,
  );
  console.log('| Scenario | Procyon | Native copy |\n| --- | --- | --- |');
  for (const { scenario, procyon, native } of results) {
    console.log(`| ${scenario} | ${procyon} | ${native ?? ''} |`);
  }
} finally {
  await cleanUp();
}
