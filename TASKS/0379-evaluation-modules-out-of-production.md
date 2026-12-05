# 0379 Move evaluation modules out of the production build

Status: done
Priority: low
Subsystem: backend, eval
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. `semantic_production_evaluation.rs` (2.7k), `knowledge_evaluation.rs`
(3.1k) and `semantic_evaluation.rs` are compiled into every fm-application build although they
serve evaluation/qualification runs.

## Acceptance Criteria
- Each module is either clearly required at runtime (documented in Agent Notes) or moved behind a cargo feature / into a dev or eval crate
- Release builds no longer compile unused evaluation code; CI still builds and runs the evaluations

## Implementation Notes
- Check who calls them (`rg semantic_production_evaluation`, hosts in `apps/*`, release preflight scripts) before moving.
- See docs/semantic-operations.md for the qualification flow.

## Agent Notes
- Callers (`rg`): only `crates/fm-application/examples/*` (5), `tests/knowledge_retrieval_evaluation.rs`, and release scripts
  that `cargo run --example ...`; no `apps/*` host and no production module uses them. None is needed at runtime.
- `knowledge_evaluation`, `semantic_evaluation`, `semantic_production_evaluation` are now behind cargo feature `evaluation`
  (off by default; `zvec` implies it). A self dev-dependency in `fm-application/Cargo.toml` turns it on for tests, examples and
  `--all-targets` builds, so CI (`cargo nextest`, clippy `--all-targets`) and the release scripts that run the examples need no change.
- Checked: a plain `cargo check -p fm-application --lib` builds with features `[]`; clippy `-D warnings` is clean with and without
  `--all-targets`; the 57 evaluation tests still pass.
