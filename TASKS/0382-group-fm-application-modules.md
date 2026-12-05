# 0382 Group fm-application modules into folders

Status: open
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
- Created from the 2026-12-05 review; not started.
