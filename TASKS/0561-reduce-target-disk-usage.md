# 0561 Reduce `target/` disk usage during development

Status: open
Priority: medium
Subsystem: build
Depends on: none

## Context
`target/debug` reached 223 GB (217 GB in `debug/deps`, 55,490 files) some time after a
`cargo clean` (measured 2026-12-28 on macOS). Debug info is already `line-tables-only` and
incremental builds are off. Each file directly under a crate's `tests/` is linked as its own binary
with all its dependencies: there were 196 of them, 179 in 17 crates that have more than one. This is
the likely cause, but not yet measured. Dependencies also carry line tables that nobody steps
through.

## Acceptance Criteria
- `Cargo.toml` turns debug info off for dependencies; workspace crates keep line numbers.
- Each crate with more than one integration test file has one `tests/it/` binary, apart from the
  files listed under Decisions.
- `cargo nextest list` shows the same number of tests per crate before and after.
- Sizes before and after each phase are recorded in Agent Notes.

## Start here
- `Cargo.toml` (`[profile.dev]`), `.config/nextest.toml`
- `apps/fm-server/tests/common/mod.rs`
- `.github/workflows/release-semantic-components.yml` (`--test packaged_production`,
  `--test semantic_indexing`)
- `crates/fm-semantic-components/tests/acceptance.rs` (`lifecycle_lock_child_process`)

## Steps
Phase A (one PR): debug info.
1. Run `cargo clean && cargo nextest run --workspace --no-run`. Record `du -sh target/debug`,
   `du -sh target/debug/deps` and `ls target/debug/deps | wc -l`.
2. Add to `Cargo.toml`, keeping the existing per-package overrides:
   ```toml
   [profile.dev.package."*"]
   debug = false
   ```
3. Repeat step 1 and record the numbers. Staging the root `Cargo.toml` makes the pre-commit hook
   lint the whole workspace, so commit in the background.

Phase B (one PR per crate, largest first: `fm-application`, `fm-server`, `fm-semantic-worker`,
`fm-semantic-library`, then the rest).
1. Record `cargo nextest list -p <crate>`.
2. `git mv tests/<name>.rs tests/it/<name>.rs` and add `mod <name>;` to `tests/it/main.rs`. Cargo
   finds `tests/it/main.rs` itself, so no `[[test]]` entry is needed.
3. `fm-server`: declare `mod common;` once in `main.rs` (move `tests/common/` to
   `tests/it/common/`) and replace each file's `mod common;` with `use crate::common;`.
4. Fix relative paths in `include_str!`, `include_bytes!` and `#[path]`: each file is now one
   directory deeper.
5. `acceptance.rs`: pass the module-qualified name (`acceptance::lifecycle_lock_child_process`) to
   `--exact`, and check that the child test really runs.
6. Update `--test <name>` commands in doc comments, READMEs and workflows
   (`git grep -nE -e '--test [a-z_0-9]+'`).
7. Run `cargo nextest list -p <crate>` again and compare the counts.

## Verify
- `cargo nextest run --workspace` and `cargo test --doc --workspace`
- `pnpm run lint`
- `pnpm run release:preflight` (note in Agent Notes if the Gemma gate reports a change)
- Label the PRs `full-ci`: some moved tests are macOS- or Windows-specific.

## Out of scope / Decisions
- Keep `crates/fm-application/tests/semantic_indexing.rs` and
  `crates/fm-semantic-worker/tests/packaged_production.rs` as their own targets: the release
  workflow builds them by name.
- Crates with a single test file stay as they are.
- No `cargo hakari` and no shared `CARGO_TARGET_DIR` in this task.
- Sweeping stale artifacts stays a manual step on the developer's machine.

## Agent Notes
