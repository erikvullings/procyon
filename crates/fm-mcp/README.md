# sendril-mcp

A [Model Context Protocol](https://modelcontextprotocol.io) client that offers a server's tools to
[`sendril-agent`](https://crates.io/crates/sendril-agent).

## What it does

- **Transports:** stdio (a child process) and streamable HTTP.
- **Versions:** the stateless revision 2026-07-28 and the `initialize` revisions 2024-11-05 to
  2025-11-25, negotiated per server.
- **A supervised source:** connects, lists tools, refreshes them when the server says they
  changed, reconnects with bounded backoff and gives up cleanly.
- **Input requests** (elicitation, sampling, roots) through a handler you provide.

Settings and secrets stay yours: you pass a ready transport.

## Use

`spawn_source` keeps one server connected and registers its tools in a `SourceRegistry`;
`SourceRegistry::install` adds them to a turn's tool registry as `<server>__<tool>`. Their results
are capped, redacted and marked as data. A tool that is not both declared read-only and from a
trusted source needs your `SourceGate` (or permission gate) to allow each call.
[`examples/list_tools.rs`](https://github.com/erikvullings/procyon/blob/main/crates/fm-mcp/examples/list_tools.rs):

```bash
cargo run --example list_tools -- npx -y @modelcontextprotocol/server-everything
```

## More

- [How the harness works](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/README.md): protocols, [safety model](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/safety.md), [writing a host](https://github.com/erikvullings/procyon/blob/main/docs/agent-harness/writing-a-host.md).
- [`sendril`](https://crates.io/crates/sendril): a command-line coding agent built on these crates, and a complete small host to copy from.

Part of [Procyon](https://github.com/erikvullings/procyon). Pre-1.0: the API may change between minor versions. MIT licensed.
