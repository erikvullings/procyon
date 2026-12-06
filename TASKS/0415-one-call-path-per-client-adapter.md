# 0415 One call path per client adapter

Status: done
Priority: high
Subsystem: frontend
Depends on: 0414

## Context

The three `FileManagerClient` adapters each repeated one idea hundreds of times:

- `mock-file-manager-client.ts`: 280 of ~290 methods were `return this.xClient.m(...)` forwarders.
- `http-file-manager-client.ts` (4,020 lines): ~240 copies of `signal === undefined ? undefined : { signal }`,
  ~230 `response.status !==` checks and ~228 `unexpectedResponseError(...)` calls.
- `tauri-file-manager-client.ts`: 253 methods accepted `_signal` and ignored it, so cancelling a
  request did nothing on desktop while it rejected over HTTP.
- Stale docs: the HTTP/Tauri class docstrings promised `NotImplementedError` stubs, and
  `file-manager-client.ts` claimed `createFileManagerClient` assembles sub-clients.

## Acceptance Criteria

- Mock composite has no per-method forwarders; its type stays the full `FileManagerClient`.
- HTTP adapter turns generated responses into values through one helper; status/error semantics
  are pinned by tests of that helper and unchanged per method (operation name and expected status
  copied by the migration, never re-typed).
- Tauri adapter has one `invoke` path that honours `AbortSignal`.
- A parity test exercises every adapter method that takes a `signal` with an already-aborted one.
- Docs describe what the code does.

## Implementation Notes

- `api/client/compose-clients.ts`: `delegateMethods(Composite, { partKey: PartClass, ... })` installs
  forwarders on the composite's prototype (so `vi.spyOn(MockFileManagerClient.prototype, ...)` and
  subclassing, used by `app/transport-parity.test.ts`, keep working). The composite type is an
  interface merged into the class (`interface MockFileManagerClient extends ConnectionClient, ...`).
  Duplicate method names across parts throw at load.
- `api/client/http-call.ts`: `init(signal)` and `expectStatus(operation, status, request)`; the
  return type is `Extract<R, { status: S }>['data']`, so each call site keeps its narrowing.
  220 call sites were migrated by script (`await expectStatus('op', 200, requestX(args, init(signal)))`);
  12 status checks remain on purpose (those that map a non-200 to a fallback value or a structured
  error: `listDirectory`, icon/thumbnail/tags/comment lookups, `generatedImageBytes`,
  image progress, plugin enable/disable).
- `invoke(command, args?, signal?)` in the Tauri adapter: a pre-aborted signal rejects before the
  command is sent; an abort mid-flight rejects with `signal.reason` (an `AbortError`, as `fetch`
  does). **The Rust command keeps running**: only the frontend stops waiting, so long jobs must
  still be cancelled through their job-cancel command. 252 methods now pass their signal.

## Agent Notes

- Done: all five items. Frontend suite, tsc and Biome green.
- Not verified: Tauri abort behaviour against a real desktop host; mid-flight abort is covered with
  a mocked `invoke` only.
- `api/client/transport-parity.test.ts` is new (the brief said "grow"; it did not exist there, only
  `app/transport-parity.test.ts` for event streams). Its HTTP check asserts only a loose
  upper bound on methods that resolve despite an aborted signal (desktop-only stubs, URL
  builders); the Tauri check is strict (no command sent, no resolution).
- The "pin behaviour before migrating" step was done for the helper (`http-call.test.ts`); the
  per-method behaviour is protected by the existing 1,975-line HTTP adapter test plus the
  mechanical nature of the migration, not by new per-method tests.
- The mock adapter's `notesClient` field is `protected`, not `private`: it is only read by name
  through `delegateMethods`, which `noUnusedLocals` cannot see.
