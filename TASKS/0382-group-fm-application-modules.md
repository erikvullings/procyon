# 0382 Group fm-application modules into folders

Status: done
Priority: low
Subsystem: backend
Depends on: 0378

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. Parent 0374. `crates/fm-application/src/lib.rs` declares 114 modules, nearly all at the
top level (110 `.rs` files directly in `src/`). Navigation by people and AI tools is the main cost.

## Acceptance Criteria
- Modules grouped into area folders (e.g. `files/`, `media/`, `remote/`, `agent/`, `knowledge/` if still present, `semantic/`, `settings/`), `lib.rs` lists < 20 top-level modules
- Pure moves (`git mv`) with no logic change, so history and blame stay usable; public re-exports unchanged

## Implementation Notes
- Do after 0378 so modules leaving the crate are not moved twice.
- Split into several mechanical commits, one per folder.

## Agent Notes
- Done on `refactor/0382-group-modules-v2` (from main after 0378). `lib.rs` now declares 13 top-level modules; 69 modules moved with `git mv` (files, directories and their `tests.rs` together) into `files/`, `media/`, `remote/`, `operations/`, `agent/`, `settings/`, each with a `mod.rs` of `pub(crate) mod` lines (`pub mod` for the ones the crate exports).
- `lib.rs` re-imports every moved module (`use files::{...}`), so all `crate::name` paths and the public paths (`fm_application::llm_profiles` etc.) are unchanged: no logic or import edits, blame stays. Trade-off: the grouped path (`crate::files::directory`) is not what code uses yet; rewrite imports later if wanted.
- Not split into one commit per folder: one mechanical commit. `knowledge_service_tests`, `appendable_test_provider`, `service/`, `workspace/`, `error`, `diagnostics` stay top-level.
- Updated four path references (frontend tests, docs).
