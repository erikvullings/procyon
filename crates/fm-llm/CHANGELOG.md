# Changelog

All notable changes to this crate. Versions follow the Procyon workspace version; the crate is
0.x, so a minor version may change the public API. The minimum supported Rust version is the
workspace `rust-version`; CI builds with the pinned toolchain in `rust-toolchain.toml`.

## Unreleased

- First changelog. See `docs/agent-harness/` in the repository for what the crate does.
- Wire protocols: Anthropic Messages, OpenAI Responses and Gemini beside OpenAI-compatible chat and Ollama (task 0466), chosen by `LlmProbeRequest.protocol`.
- Retries with `Retry-After` and stream recovery (0464).
