# Changelog

All notable changes to this crate. Versions are the crate's own (`0.1.0` is the first; independent of the Procyon release version); the crate is
0.x, so a minor version may change the public API. The minimum supported Rust version is the
workspace `rust-version`; CI builds with the pinned toolchain in `rust-toolchain.toml`.

## 0.1.3

- `MAX_MODELS`: a model list of this length may have been cut short.
- `generate_chat_pieces` and `StreamPiece`: the model's reasoning is reported as it arrives, apart
  from the answer, as are the arguments of a tool call it is writing.

## 0.1.2

- `generation_url`, `openai_chat_url`, `ollama_chat_url`: the route of each protocol (moved from
  Procyon).
- `LlmError::ContextTooLong`: a refusal because the request does not fit the context window is told
  apart from a broken connection, so a host can shorten the conversation and ask again.

## 0.1.1

- `LOCAL_SERVERS` and `find_local_servers`: the model servers that usually run on this machine
  and which of them answer (moved from Procyon).

## Unreleased

- Renamed from `fm-llm` to `sendril-llm` (the project name is sendril; the folder stays `crates/fm-llm`). Rust paths change from `fm_llm::` to `sendril_llm::`. Version starts at `0.1.0`.
- First changelog. See `docs/agent-harness/` in the repository for what the crate does.
- Wire protocols: Anthropic Messages, OpenAI Responses and Gemini beside OpenAI-compatible chat and Ollama (task 0466), chosen by `LlmProbeRequest.protocol`.
- Retries with `Retry-After` and stream recovery (0464).
