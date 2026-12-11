# 0451 "What Procyon won't do" and privacy page

Status: open
Priority: low
Subsystem: docs
Depends on: none

## Context
Arke's README has an explicit "What Arke won't do" list; rustyfiles has a PRIVACY.md listing
every network connection. Both build trust and stop repeated feature requests.

## Acceptance Criteria
- `docs/privacy.md`: every network connection Procyon can make (update checks, model and
  component downloads, LLM endpoints the user configures, remote providers, OAuth, web fetch
  by the agent), when it happens, what is sent, and how to turn it off. No telemetry statement,
  checked against the code.
- `docs/scope.md` ("What Procyon won't do"): for example native plugin libraries, silent cloud
  uploads, replacing the taskbar or desktop, an account requirement; each with a one-line
  reason linking to the ADR where one exists.
- Both linked from the README and from Settings → About.

## Agent Notes
- Derive the connection list from the code (`reqwest` clients, OAuth, updater, worker
  downloads), not from memory, and re-check it when a release adds a connection.
