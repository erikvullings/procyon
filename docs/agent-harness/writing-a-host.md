# Writing a host

A host connects the harness to a model, a folder and a person. The smallest host is the one in
`crates/fm-agent/examples/custom_tool.rs`; `crates/fm-llm/examples/local_model.rs` talks to a real
endpoint. Procyon's own host is `crates/fm-application/src/agent/agent_host/`.

## 1. A registry

```rust
let (registry, _) = ToolRegistry::from_packs(
    &[&FilesPack::default(), &SkillsPack, &WebPack],
    &PackPolicy { web: true, ..PackPolicy::default() },
);
```

Packs install groups of tools as the policy allows (files, notes, skills, web, file changes, exec,
sub-agents, plan, ask-person, run_code). Your own tool is one `TypedTool` impl plus
`registry.register(Typed(MyTool))`; the schema comes from the argument struct.

## 2. A `TurnHost`

Your model call (`generate`, returning a `ModelReply`) and your conversation
(`push_assistant`, `push_result`, `push_note`). Optional: `calling` (native or text), `compact`,
`take_steering` (messages the person sent mid-turn), `take_usage`.

## 3. A `ToolContext`

What the tools may use. Every capability is optional and a tool without its capability says so:

| Slot | Gives |
|---|---|
| `files: &dyn FileTools` | the sandboxed working folder (list, read, grep, glob, footprint check) |
| `changes: &dyn FileChanges` | edits and writes, with the approval flow |
| `commands: &dyn CommandRunner` | `exec`, with an optional `SandboxProfile` |
| `web`, `web_search` | page reads and search |
| `side_model: &dyn SideModel` | model calls outside the conversation (`summarize_file`) |
| `permission_gate` | asks the person when the policy says ask |
| `extensions: &Extensions` | anything of your own, read with `ctx.require::<T>()` |

## 4. `run_turn`

```rust
let end = run_turn(&mut host, &registry, &ctx, &options, &mut |event| { /* UI */ }).await;
```

`TurnEnd::Answer`, or an *interrupt* your registry's type parameter `I` defines (a command to
approve, a note to review, a question): the loop ends the turn, you show it, record the outcome as
that call's result and run the turn again.

## 5. Test without a model

Wrap your live host in a `cassette::Recorder` once, commit the JSON, and replay it with
`cassette::ReplayHost` in tests (`examples/replay_cassette.rs`). For model-free evaluation use the
trajectory and the benchmark runner in `fixtures/agent-bench`.
