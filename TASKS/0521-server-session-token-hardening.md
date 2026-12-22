# 0521 fm-server session tokens: HMAC, constant-time check, no tokens in logs

Status: done
Priority: high
Subsystem: backend, server, security
Depends on: 0064

## Context
`apps/fm-server/src/auth.rs` issues tokens as `hex(SHA-256(secret ‖ nonce)) + "-" + nonce` and
verifies them by recomputing the hash and comparing hex strings with `==`. Issues:
- **Non-constant-time comparison.** `hash_hex == expected_hash` returns at the first differing byte.
  For a server exposed beyond loopback (behind the documented reverse proxy) that is a timing
  side channel on the only credential.
- **SHA-256(secret ‖ message) is not a MAC.** It is open to length extension. HMAC-SHA256 is the
  standard construction; `hmac` is a small dependency.
- **Tokens in URLs end up in logs.** The token is also accepted as `?token=` on *every* route, not
  only on the SSE stream, and `TraceLayer` logs `uri = %request.uri()` (`lib.rs`) with the query
  string. Reverse-proxy access logs, browser history and `Referer` headers leak it the same way.
- **One token per server run, printed to stdout, never expiring.** Whoever sees the startup log (a
  container log collector, a shared terminal) holds full filesystem access until restart, and
  there is no revocation short of restarting.
- With auth disabled for development the server refuses non-loopback binds, which is good. But a
  loopback server does not check the `Host` header, so DNS rebinding can reach the unauthenticated
  health route and, with auth disabled, everything.

## Acceptance Criteria
- Tokens are HMAC-SHA256 over a nonce and an issue time, verified with a constant-time comparison
  (`subtle` or `hmac::Mac::verify_slice`).
- `?token=` is accepted only on the SSE stream and media URLs. Media URLs use short-lived,
  path-scoped tokens minted by an authenticated call.
- The request URI is logged with `token` redacted; a test asserts no token appears in captured logs.
- Tokens carry an expiry (configurable, default 30 days for device tokens, minutes for media
  tokens). A "pair a browser" flow replaces printing a long-lived token: a one-time code printed
  at startup is exchanged once for a device token. Device tokens can be listed and revoked, and
  survive restarts (secret stored in the app data folder with owner-only permissions).
- `Host` header allow-list (loopback names plus configured public names); other hosts get 421.
- Security headers on API responses (`X-Content-Type-Options`, `Cache-Control: no-store` for
  authenticated JSON).
- Tests: forged and truncated tokens rejected; expired token rejected; revoked token rejected;
  rebinding `Host` rejected.

## Start here
- `apps/fm-server/src/auth.rs` (token issue/verify, ~80–140).
- `apps/fm-server/src/lib.rs` (`TraceLayer`, middleware, routes).
- `apps/fm-server/src/main.rs` (prints the token at startup).

## Steps
One PR each: HMAC + constant time, log redaction + query scope, expiry/pairing/revocation, Host check.
1. Replace the token format with `v2.<nonce_b64>.<issued_unix>.<mac_b64>` where
   `mac = HMAC-SHA256(secret, "v2" || nonce || issued_unix)` (`hmac` + `sha2` crates). Verify with
   `Mac::verify_slice` (constant time). Reject v1 tokens after one release with a clear message.
2. Redact: wrap `TraceLayer`'s span maker to log the URI with any `token` query parameter replaced by
   `token=REDACTED`. Test by capturing logs with `tracing-subscriber`'s test writer.
3. Accept `?token=` only on the SSE route and media routes; everywhere else require the
   `Authorization: Bearer` header.
4. Media tokens: `POST /auth/media-token { path }` returns a token bound to that path prefix, valid
   10 minutes.
5. Expiry: device tokens carry `issued_unix`; reject after `auth.device_token_days` (default 30).
6. Pairing: at startup print a 6-digit one-time code (valid 10 minutes) instead of a token;
   `POST /auth/pair { code, device_name }` returns a device token once. Store device records
   (id, name, issued, last_seen, revoked) in the app data folder (file mode 0600). Settings list
   devices and revoke them.
7. Host check middleware: allow `localhost`, `127.0.0.1`, `[::1]` and configured `public_hosts`;
   others get 421.
8. Add `X-Content-Type-Options: nosniff` to all responses and `Cache-Control: no-store` to
   authenticated JSON.

## Verify
- Tests: forged, truncated, expired, revoked tokens rejected; `?token=` refused on non-SSE routes;
  logs contain no token; wrong `Host` gets 421; pairing code works once.
- `cargo nextest run -p fm-server`; `pnpm api:export && pnpm api:generate && pnpm api:check`;
  `pnpm --dir frontend exec vitest run src/api`; `pnpm run lint`

## Model guidance
Recommended: **stronger model + human review**. Reason: authentication: token format, constant-time checks, pairing and revocation are security-critical.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge, and a person signs off in Agent Notes before release.

## Agent Notes
- 2026-12-20 claude: drafted from the server security review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: implemented in one change (backend, regenerated client, gate). v2 tokens
  (`v2.<kind>.<id>.<exp>.<scope>.<mac>`), constant-time verify, `?token=` only for device tokens on
  SSE and media tokens on `/api/v1/media` and `/api/v1/map/tiles`, URI redaction in the trace span
  (test captures logs), pairing code + `POST /auth/pair`, device list/revoke endpoints, secret and
  device list persisted owner-only in the settings dir, `Host` allow-list (421, `publicHosts`),
  `nosniff` + `no-store`. Frontend: the gate now takes the pairing code; media and map URLs use
  cached media tokens. Known limits: (1) the pairing code is printed only at startup, so a later
  new device needs a restart (or `issue_token`-style tooling); (2) a media token lives 10 minutes,
  so a `<video>` that keeps seeking, or map tiles, after that fail with 401 until the page asks
  for a new URL; (3) no settings UI for listing or revoking devices yet (API only); (4) the
  `public_hosts` check also gates `/health`. Needs human security review before release.
- 2026-12-20 claude: Review fixes: OS randomness (`fm_credentials::random_bytes`), rejection-sampled pairing code, `percent-encoding`, media scope matches on a `/` boundary, wrong pairing guesses pause pairing 60 s instead of burning the code, persistent device list written atomically and fails closed (unlisted device refused, corrupt file kept as `.corrupt`), `/health` exempt from the Host check.
- 2026-12-22 claude: security review (code review agent) findings fixed: media tokens are bound to
  the exact `location`/`locations` value and to the device (revoking ends them); the device token
  is no longer accepted in any URL (the event stream uses a media token and closes at the next
  keep-alive after revocation); `archive://` locations are checked against the accessible roots by
  the file they read.
