# Changelog

All notable changes to this crate. Versions are the crate's own (`0.1.0` is the first; independent of the Procyon release version); the crate is
0.x, so a minor version may change the public API. The minimum supported Rust version is the
workspace `rust-version`; CI builds with the pinned toolchain in `rust-toolchain.toml`.

## Unreleased

- Renamed from `fm-mcp` to `sendril-mcp` (the project name is sendril; the folder stays `crates/fm-mcp`). Rust paths change from `fm_mcp::` to `sendril_mcp::`. Version starts at `0.1.0`.
- Security: HTTP redirects are followed only on the server's own origin, so configured headers such as
  an API key never reach another one.
- First changelog. See `docs/agent-harness/` in the repository for what the crate does.
- MCP protocol versions 2024-11-05 to 2026-07-28: stateless requests, `server/discover`, `subscriptions/listen`, cache scope, multi-round-trip input requests and the tasks extension (tasks 0470, 0473).
