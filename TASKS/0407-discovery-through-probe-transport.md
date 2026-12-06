# 0407 Local-server discovery through the probe transport seam

Status: open
Priority: low
Subsystem: backend, llm
Depends on: none

## Context
Candidate 5 of the 2026-12-14 architecture review. `llm_profiles/discovery.rs` `detect()` builds
its own `reqwest::Client` (no proxy, no redirects, `PROBE_TIMEOUT`) and calls `fm_llm::
read_bounded_body`, around the `LlmProbeTransport` seam that the rest of `llm_profiles` injects
and fakes in tests. Detection can therefore not be tested without real local ports.

## Acceptance Criteria
- `detect()` takes an `LlmProbeTransport` and no longer constructs a `reqwest::Client`
- A discovery test runs through a fake transport: a server found, one refusing, a non-success
  status and an oversized body
- Production behaviour is unchanged: no proxy, no redirects, same timeout, same body bound

## Implementation Notes
- The trait today has chat-template and model-limit probes; discovery needs a bounded GET of a
  URL. Add one method (e.g. `get_bounded`) with a default that reports unsupported, implemented
  by `ReqwestLlmProbeTransport` with the client settings above.
- `discovery.rs` line ~236 already constructs `ReqwestLlmProbeTransport`; thread it from there.
- Keep `fm-llm`'s interface narrow: do not add image or other non-chat methods here (see the
  review's scope caution on candidate 4).

## Agent Notes
- Not started.
