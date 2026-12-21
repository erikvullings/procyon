#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
// Builds and tests the agent harness crates (`sendril-agent`, `sendril-llm`, `sendril-mcp`) and the
// `sendril` command-line agent (`packaging/sendril`, task 0543) on their own, in an empty workspace
// that holds nothing but them and crates.io dependencies (task 0542). A path dependency on any other
// Procyon crate fails here, which is the point.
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
/** The harness crates: the published name and the folder under `crates/` (kept from before the rename). */
export const HARNESS = [
  { name: 'sendril-agent', dir: 'fm-agent' },
  { name: 'sendril-llm', dir: 'fm-llm' },
  { name: 'sendril-mcp', dir: 'fm-mcp' },
];
export const HARNESS_CRATES = HARNESS.map(({ name }) => name);
/** The command-line agent: its own workspace in the repository, a member of the temporary one. */
export const CLI = { name: 'sendril', dir: 'packaging/sendril' };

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
  const internal = HARNESS.map(
    ({ name, dir }) => `${name} = { path = "crates/${dir}", version = "0.1" }`,
  ).join('\n');
  return [
    '[workspace]',
    'resolver = "3"',
    `members = [${[...HARNESS.map(({ dir }) => `"crates/${dir}"`), `"${CLI.dir}"`].join(', ')}]`,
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

/**
 * The CLI's manifest as a member of the temporary workspace: its own `[workspace]` table (which
 * keeps it out of Procyon's workspace) is dropped, the rest is kept as it is.
 */
export function cliManifest(cliToml) {
  return cliToml.replace(/^\[workspace\]\s*$/m, '');
}

/**
 * The `path` dependencies of the CLI that are not one of the harness crates. The CLI may use
 * `sendril-agent`, `sendril-llm` and `sendril-mcp` and nothing else of Procyon.
 */
export function foreignPathDependencies(cliToml) {
  const allowed = HARNESS.map(({ dir }) => `../../crates/${dir}`);
  // An inline table of a dependency; `[[bin]] path = ...` is a file, not a dependency.
  return [...cliToml.matchAll(/\{[^}]*\bpath\s*=\s*"([^"]+)"[^}]*\}/g)]
    .map((match) => match[1])
    .filter((path) => !allowed.includes(path));
}

function main() {
  const args = new Set(process.argv.slice(2));
  const folder = mkdtempSync(join(tmpdir(), 'standalone-agent-'));
  try {
    for (const { dir } of HARNESS) {
      cpSync(join(repoRoot, 'crates', dir), join(folder, 'crates', dir), {
        recursive: true,
        filter: (source) => !source.includes(`${sep}${dir}${sep}target`),
      });
    }
    const cliToml = readFileSync(join(repoRoot, CLI.dir, 'Cargo.toml'), 'utf8');
    const foreign = foreignPathDependencies(cliToml);
    if (foreign.length > 0) {
      throw new Error(`${CLI.name} depends on more than the harness crates: ${foreign.join(', ')}`);
    }
    cpSync(join(repoRoot, CLI.dir), join(folder, CLI.dir), {
      recursive: true,
      filter: (source) =>
        !source.includes(`${sep}sendril${sep}target`) && !source.endsWith('Cargo.lock'),
    });
    writeFileSync(join(folder, CLI.dir, 'Cargo.toml'), cliManifest(cliToml));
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
    console.log('the harness crates and the sendril CLI build, test and document on their own');
  } finally {
    if (!args.has('--keep') && !args.has('--manifest-only'))
      rmSync(folder, { recursive: true, force: true });
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
