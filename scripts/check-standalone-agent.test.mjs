// The standalone manifest keeps the harness crates and drops nothing they need (task 0542).
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';

import {
  CLI,
  cliManifest,
  foreignPathDependencies,
  HARNESS,
  repoRoot,
  standaloneManifest,
} from './check-standalone-agent.mjs';

const manifest = standaloneManifest(readFileSync(join(repoRoot, 'Cargo.toml'), 'utf8'));

test('the standalone workspace has the three crates as members and as path dependencies', () => {
  for (const { name, dir } of HARNESS) {
    assert.match(manifest, new RegExp(`members = \\[[^\\]]*"crates/${dir}"`));
    assert.match(
      manifest,
      new RegExp(`^${name} = \\{ path = "crates/${dir}", version = "0\\.1" \\}$`, 'm'),
    );
  }
  assert.equal(manifest.match(/^sendril-agent\b/gm)?.length, 1, 'sendril-agent is declared once');
});

test('it carries the package defaults, the external dependencies and the lints', () => {
  assert.match(manifest, /\[workspace\.package\]\nedition = "2024"/);
  assert.match(manifest, /^reqwest\b/m);
  assert.match(manifest, /^schemars\b/m);
  assert.match(manifest, /\[workspace\.lints\.rust\]\nmissing_docs = "warn"/);
  assert.match(manifest, /\[workspace\.lints\.clippy\]/);
});

test('every crate declares what crates.io needs', () => {
  for (const { name, dir } of HARNESS) {
    const toml = readFileSync(join(repoRoot, 'crates', dir, 'Cargo.toml'), 'utf8');
    assert.match(toml, new RegExp(`^name = "${name}"$`, 'm'));
    assert.match(toml, /^version = "0\.1\.\d+"$/m);
    for (const key of [
      'description',
      'license.workspace',
      'repository.workspace',
      'readme',
      'keywords',
      'categories',
      'rust-version.workspace',
    ]) {
      assert.ok(toml.includes(`${key} =`), `${name} lacks ${key}`);
    }
  }
});

test('the command-line agent is a member and loses only its own workspace table', () => {
  assert.match(manifest, new RegExp(`members = \\[[^\\]]*"${CLI.dir}"`));
  const toml = readFileSync(join(repoRoot, CLI.dir, 'Cargo.toml'), 'utf8');
  assert.match(toml, /^\[workspace\]$/m, 'it is its own workspace in the repository');
  const member = cliManifest(toml);
  assert.doesNotMatch(member, /^\[workspace\]$/m);
  assert.match(member, /^name = "sendril"$/m);
  assert.match(member, /^sendril-agent = /m);
});

test('the command-line agent depends on the harness crates and no other Procyon crate', () => {
  const toml = readFileSync(join(repoRoot, CLI.dir, 'Cargo.toml'), 'utf8');
  assert.deepEqual(foreignPathDependencies(toml), []);
  assert.deepEqual(
    foreignPathDependencies(
      'a = { path = "../../crates/fm-application" }\nb = { path = "../../crates/fm-llm" }',
    ),
    ['../../crates/fm-application'],
  );
});
