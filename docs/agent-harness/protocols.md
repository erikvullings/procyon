# Text protocol and native tool calls

A host picks one per model through `TurnHost::calling()`.

## Native

The endpoint takes the tool list as structured specs (`ToolRegistry::specs_for`) and answers with
structured calls. `sendril-llm` keeps them as values end to end: `ChatOutcome::Generated.calls` holds
`NativeCall { id, name, arguments }`, the conversation holds `Message::Assistant { calls, .. }` and
one `Message::ToolResult` per call id. A `TOOL` line a model writes in prose is **text**, never a
call. Reasoning the provider returns travels in `Reasoning.provider_payload` and is replayed where
the provider wants it back (Anthropic thinking blocks with signatures, Responses reasoning items,
Gemini thought signatures). A call that was dropped (a cut-off reply, a call limit) still gets a
result, so the conversation stays valid.

## Text

For models without native calling, the registry describes the tools in the system prompt
(`compose_system_prompt`) and the model writes one line per call:

```
TOOL {"tool":"read_file","path":"src/main.rs"}
```

The parser is forgiving, because weak models are not exact: it repairs JSON (single quotes, trailing
commas, fenced blocks), accepts argument aliases (`file_path` for `path`), and answers an unknown
tool name with a suggestion (`Did you mean read_file?`). Arguments are checked against the tool's
schema before any call runs; a wrong call returns a uniform error naming the expected arguments.

## What does not depend on the choice

Tools, permissions, footprints, compaction and the repeat guard are the same. Results are bounded
(`TurnOptions::max_result_bytes`), filtered (`ResultFilter`, e.g. secret redaction) and then pushed.
A reply that stops after announcing more work can be nudged (`ContinueNudge`); a reply cut off at
its limit is retried once with a request to continue.

## Wire protocols (`sendril-llm`)

`WireProtocol` picks the dialect per endpoint: `OpenAiChat`, `Ollama`, `AnthropicMessages`,
`OpenAiResponses`, `Gemini`. `WireProtocol::detect(url)` names the protocol for addresses that
settle it (`api.anthropic.com`, `generativelanguage.googleapis.com`). Every protocol shares the
retry loop (`Retry-After`, 429/5xx backoff, resuming broken streams) and reports usage with cache
reads in `TokenUsage.cached`.
