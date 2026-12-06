# 0374 fm-application deepening after the 2026-12 review

Status: done
Priority: medium
Subsystem: backend
Depends on: none

## Context
From the 2026-12-05 code review of `fm-application` and `fm-agent`. fm-application has grown to ~162k lines (175 files, ~140k in `src/`, ~21k in
`tests/`), 114 flat top-level modules in `lib.rs`. Largest non-test code: `service.rs` 6.3k,
`operation_planner.rs` 4.3k, `semantic_components.rs` 4.1k, `llm_profiles.rs` 3.6k. Error
handling is healthy (4 non-test `unwrap`/`expect` in `service.rs`). This parent tracks the
structural follow-ups; it has no code of its own.

## Acceptance Criteria
- 0375–0382 are done or cancelled with a recorded reason

## Implementation Notes
- Subtasks: 0375 thin facade, 0376 `from_config` builders, 0377 split `llm_profiles`, 0378 `fm-knowledge` crate, 0379 eval modules out of production, 0380 split `operation_planner`, 0381 unified agent session, 0382 module folders.
- Read 0119–0123, 0288 and 0293 Agent Notes first: earlier passes shrank the facade and it regrew; they record why they stopped where they did.
- No behaviour change; `pnpm lint`, `cargo nextest run --workspace`, `pnpm api:check` stay green.

## Agent Notes
- Created from the 2026-12-05 review.
- 2026-12-06 claude: done. 0375-0382 are all done (PRs #152, #153, #155, #158, plus 0377/0380/0381 earlier). `lib.rs` declares 11 top-level modules instead of 114; the knowledge/semantic cluster is its own crate (`fm-knowledge`, with `fm-llm` beneath it), the facade delegates to `service/*.rs` builders and capability services, and incremental `cargo check -p fm-application` went from about 18 s to about 7 s. Left over, recorded in 0375/0376: six facade methods still at 26-30 lines, and `from_config` is 159 lines because of the flat struct literal.
