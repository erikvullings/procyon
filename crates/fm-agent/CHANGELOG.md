# Changelog

All notable changes to this crate. Versions follow the Procyon workspace version; the crate is
0.x, so a minor version may change the public API. The minimum supported Rust version is the
workspace `rust-version`; CI builds with the pinned toolchain in `rust-toolchain.toml`.

## Unreleased

- First changelog. See `docs/agent-harness/` in the repository for what the crate does.
- Public API reshaped (task 0475): the root holds the harness core; `lessons`, `command_effects`, `compact`, `trajectory`, `cassette`, `checkpoint`, `instructions`, `custom`, `patch`, `edit`, `store`, `output`, `protocol`, `paths`, `schema_check` and `text` are public modules. `TurnOptions::filter_result` takes a `ResultFilter` closure.
- Added `apply_patch`, `ask_person`, `web_search`, image tool results, `run_code` (feature `run-code`), permission policy, retries-aware `ReplySink`, native tool calls kept as values (0463).
