# sendril-llm

Provider-neutral LLM requests with streaming, for hosts of
[`sendril-agent`](https://crates.io/crates/sendril-agent).

## What it does

- **Protocols:** OpenAI-compatible chat completions (Ollama, llama.cpp, LM Studio, vLLM, oMLX,
  hosted services), Ollama, Anthropic Messages, OpenAI Responses and Gemini.
- **Streaming** with a size bound and cancellation; native tool calls, reasoning and token counts
  come back typed.
- **Retries** with backoff and `Retry-After`, recovery from broken streams.
- **Thinking effort:** which parameters ask a given model to think, from a model catalogue and
  the chat template.
- **Discovery:** the models an endpoint serves and their context limits, where it reports them.

It stores nothing: endpoint, model and key arrive in an `LlmProbeRequest` per call.

`find_local_servers(LOCAL_SERVERS, &transport, &cancellation)` tells which model servers answer on
this machine and what they serve.

## Use

Build an `LlmProbeRequest` and an `LlmChatGeneration`, then call `generate_chat_streamed` on a
`ReqwestLlmProbeTransport` (trait `LlmProbeTransport`, so tests can fake it).
[`examples/local_model.rs`](https://github.com/erikvullings/procyon/blob/main/crates/fm-llm/examples/local_model.rs) is a whole agent with one
tool of its own against a local endpoint:

```bash
MODEL=qwen3:30b cargo run --example local_model -- "What time is it?"
```

## More

- [How the harness works](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/README.md): protocols, [safety model](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/safety.md), [writing a host](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/writing-a-host.md).
- [`sendril`](https://crates.io/crates/sendril): a command-line coding agent built on these crates, and a complete small host to copy from.

Part of [Procyon](https://github.com/erikvullings/procyon). Pre-1.0: the API may change between minor versions. MIT licensed.
