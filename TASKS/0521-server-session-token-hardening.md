# 0521 fm-server session tokens: HMAC, constant-time check, no tokens in logs

Status: open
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

## Agent Notes
- 2026-12-20 claude: drafted from the server security review.
