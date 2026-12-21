#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
// Builds and tests the agent harness crates (`fm-agent`, `fm-llm`, `fm-mcp`) on their own, in an
// empty workspace that holds nothing but them and crates.io dependencies (task 0542). A path
// dependency on any other Procyon crate fails here, which is the point.
//
//   node scripts/check-standalone-agent.mjs [--offline] [--keep] [--manifest-only]
//
// `--offline` builds from the local registry cache; `--keep` leaves the temporary workspace for
// inspection; `--manifest-only` writes the workspace, prints its folder and stops, and always
// leaves it (the folder is yours to delete).
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

export const repoRoot = dirname(dirname(fileURLToPath(import.meta.url)));
export const HARNESS_CRATES = ['fm-agent', 'fm-llm', 'fm-mcp'];

/** The text of the section `[name]` of a TOML file, without its header. */
function section(toml, name) {
  const start = toml.indexOf(`\n[${name}]`);
  if (start < 0) throw new Error(`no [${name}] in the root Cargo.toml`);
  const body = toml.slice(start + name.length + 3);
  const end = body.search(/\n\[/);
  return end < 0 ? body : body.slice(0, end);
}

/** The root manifest of the standalone workspace, from the repository's own. */
export function standaloneManifest(rootToml) {
  const dependencies = section(rootToml, 'workspace.dependencies')
    .split('\n')
    // Internal crates are rewritten below; every other entry is a crates.io dependency (or a path
    // the harness crates do not use, which Cargo never reads).
    .filter(
      (line) =>
        !HARNESS_CRATES.some((name) => line.startsWith(`${name} `) || line.startsWith(`${name}=`)),
    )
    .join('\n');
  const internal = HARNESS_CRATES.map((name) => `${name} = { path = "crates/${name}" }`).join('\n');
  return [
    '[workspace]',
    'resolver = "3"',
    `members = [${HARNESS_CRATES.map((name) => `"crates/${name}"`).join(', ')}]`,
    '',
    '[workspace.package]',
    section(rootToml, 'workspace.package').trim(),
    '',
    '[workspace.dependencies]',
    internal,
    dependencies.trim(),
    '',
    '[workspace.lints.rust]',
    section(rootToml, 'workspace.lints.rust').trim(),
    '',
    '[workspace.lints.clippy]',
    section(rootToml, 'workspace.lints.clippy').trim(),
    '',
  ].join('\n');
}

function main() {
  const args = new Set(process.argv.slice(2));
  const folder = mkdtempSync(join(tmpdir(), 'standalone-agent-'));
  try {
    for (const name of HARNESS_CRATES) {
      cpSync(join(repoRoot, 'crates', name), join(folder, 'crates', name), {
        recursive: true,
        filter: (source) => !source.includes(`${sep}${name}${sep}target`),
      });
    }
    writeFileSync(
      join(folder, 'Cargo.toml'),
      standaloneManifest(readFileSync(join(repoRoot, 'Cargo.toml'), 'utf8')),
    );
    cpSync(join(repoRoot, 'Cargo.lock'), join(folder, 'Cargo.lock'));
    cpSync(join(repoRoot, 'rust-toolchain.toml'), join(folder, 'rust-toolchain.toml'));
    if (args.has('--manifest-only')) {
      console.log(folder);
      return;
    }
    const offline = args.has('--offline') ? ['--offline'] : [];
    const env = { ...process.env, RUSTDOCFLAGS: '-D warnings' };
    for (const command of [
      ['test', '--workspace', ...offline],
      ['doc', '--workspace', '--no-deps', ...offline],
    ]) {
      const result = spawnSync('cargo', command, { cwd: folder, stdio: 'inherit', env });
      if (result.status !== 0) {
        console.error(`cargo ${command[0]} failed in ${folder}`);
        process.exitCode = result.status ?? 1;
        return;
      }
    }
    console.log('the harness crates build, test and document on their own');
  } finally {
    if (!args.has('--keep') && !args.has('--manifest-only'))
      rmSync(folder, { recursive: true, force: true });
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
