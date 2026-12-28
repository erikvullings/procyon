# 0561 Reduce `target/` disk usage during development

Status: done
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

Measured on macOS (arm64), each from an empty `target/debug` after
`cargo nextest run --workspace --no-run`, in a separate worktree:

| | `target/debug` | `debug/deps` | files in `debug/deps` | test binaries |
| --- | --- | --- | --- | --- |
| Before | 54G | 53G | 9,223 | 257 |
| Phase A (no debug info for dependencies) | 49G | 48G | 6,344 | 257 |
| Phase B (one test binary per crate) | 12G | 11G | 4,254 | 93 |

- 6,579 tests listed before and after, same count in every crate.
- One commit per crate on local `main` instead of one PR per crate.
- `embeddinggemma_vision_parity` shares `src/gemma_compute.rs` from the root of the test binary,
  because `src/gemma_vision.rs` names it as `crate::gemma_compute`.
- With `--features gemma-native,experimental-large-pdf`,
  `isolated_pdf_images_publish_distinct_page_images_without_partial_replacement` fails in
  `src/ingestion/ingestion_tests_1.rs`, which this task did not change.
- Windows- and Linux-only tests were not compiled: CI has to confirm them.
- `pnpm run release:preflight` (2026-12-28): the Gemma gate reports the signed candidate as stale.
  Its list includes many worker sources, `Cargo.lock` and `Cargo.toml` changed before this task.
- Verified on macOS: `cargo nextest run --workspace` (6,543 passed, 36 skipped), `cargo test --doc --workspace`,
  `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings`. Counts are with default features.
