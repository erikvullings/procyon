# sendril-agent

An agent harness for Rust: you bring the model and the conversation, it runs the turn. No
dependency on any LLM client, web framework or UI.

## What it does

- **Tools with derived schemas.** A tool is one `TypedTool` implementation; the argument schema,
  the prompt section and the native tool specs come from it. Bad arguments are explained back to
  the model.
- **Both ways of calling tools.** Native tool calls, or a text protocol for models that have none.
- **A turn loop** with bounded concurrent read-only calls, repeat detection, in-turn compaction
  and early dispatch while a reply streams.
- **Permissions.** Modes plus allow/ask/deny rules, a command classifier, and an operating-system
  sandbox for commands (Seatbelt on macOS, bubblewrap on Linux; none on Windows).
- **Built-in tools:** read, search and change files (with `apply_patch`; move, copy and delete for hosts that can), run commands, fetch and
  search the web, todo list and plan mode, ask the person, sub-agents, skills (`SKILL.md`) and
  `AGENTS.md`/`CLAUDE.md`. Each needs a capability your host provides, so nothing touches the
  machine on its own.
- **Testing aids:** cassettes replay a run without a model; trajectories (also ATIF) record one.

## A tool

```rust
use schemars::JsonSchema;
use sendril_agent::{ToolContext, ToolEffect, ToolOutcome, ToolRegistry, Typed, TypedTool};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct ShoutArgs {
    /// The text to shout.
    text: String,
}

struct Shout;

#[async_trait::async_trait]
impl<I: Send + 'static> TypedTool<I> for Shout {
    type Args = ShoutArgs;
    fn name(&self) -> &'static str { "shout" }
    fn description(&self) -> &'static str { "Shouts the text." }
    fn effect(&self) -> ToolEffect { ToolEffect::ReadOnly }
    async fn run_typed(&self, _: &ToolContext<'_>, args: ShoutArgs) -> ToolOutcome<I> {
        ToolOutcome::output("Shouted", args.text.to_uppercase())
    }
}

let mut registry = ToolRegistry::<()>::new();
registry.register(Typed(Shout));
```

To run a turn, implement `TurnHost` (your model call and your message store) and call `run_turn`.
[`examples/custom_tool.rs`](https://github.com/erikvullings/procyon/blob/main/crates/fm-agent/examples/custom_tool.rs) is a complete offline
host; `cargo run --example custom_tool`.

## Crates beside it

- [`sendril-llm`](https://crates.io/crates/sendril-llm): the model requests.
- [`sendril-mcp`](https://crates.io/crates/sendril-mcp): tools from MCP servers.

## More

- [How the harness works](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/README.md): protocols, [safety model](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/safety.md), [writing a host](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/writing-a-host.md).
- [`sendril`](https://crates.io/crates/sendril): a command-line coding agent built on these crates, and a complete small host to copy from.

Part of [Procyon](https://github.com/erikvullings/procyon). Pre-1.0: the API may change between minor versions. MIT licensed.
