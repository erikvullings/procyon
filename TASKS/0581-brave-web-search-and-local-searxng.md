# 0581 Web search without running a server: Brave, and SearXNG setup

Status: open
Priority: medium
Subsystem: backend, agent, settings
Depends on: 0472

## Context
`web_search` needs a SearXNG address and is hidden without one, so most people have no search. SearXNG is a
Python web service, not a library, and its install guide is for Linux; it is not bundled.

Brave Search has a paid API: $5 per 1,000 requests with $5 credit per month (Brave, February 2026), about
1,000 searches a month without cost; a card is reportedly required. Its terms forbid storing search results.
Kagi ($12 per 1,000) can follow later.

## Acceptance Criteria
- A search provider setting: none, SearXNG (address) or Brave (key). An existing SearXNG address keeps working.
- The Brave key is kept in the credential store, never in settings files, logs, events or what the model sees.
  The CLI reads it from the environment or a key file, like its other keys (0559).
- `web_search` gains an optional period and language, passed to the provider where supported.
- Search results are only used to find pages and are not written to research files. What is stored is the page,
  read by ourselves.
- Without a provider, the assistant can say that search is not set up and how to do it.
- "Set up local search" in Settings: when Docker is available, and after confirmation, start SearXNG on a
  loopback address with JSON output on, and fill in the address. Without Docker: a short explanation.
- A wrong key, used-up credit and a rate limit have distinct messages.
- Tests: both providers with recorded answers, key not in logs or errors, settings migration, setup without Docker.

## Implementation Notes
- The `WebSearch` trait is in `crates/fm-agent/src/web.rs`; hosts are `agent_host/web_search.rs` and
  `packaging/sendril/src/web.rs`. Move both to the shared crate if 0578 has landed.
- Check Brave's current price and terms before writing user-facing text: the figures above will age.
- Pin the SearXNG image version, and remove only the container we created.

## Agent Notes
- 2027-01-02 claude: planned, not started.
