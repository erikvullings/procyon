# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

# Environment Setup
- Local macOS capabilities and optimized CLI tools are mapped in `~/.config/ai/tools.md`. Read this file to use optimized search/replace and parsing binaries.

## What this is

Procyon: a dual-pane file manager. Rust workspace (Axum server + Tauri desktop shell) with a
Mithril/TypeScript frontend shared by both hosts. Full spec:
[file-manager-coding-agent-spec.md](file-manager-coding-agent-spec.md) (authoritative wherever this
file or `AGENTS.md` drift from it). Task-by-task implementation status:
[TASKS/README.md](TASKS/README.md) — read the relevant `TASKS/NNNN-*.md` file before touching an
area it covers; it establishes the contract (types, module boundaries), not just history.

## Commands

Run from the repo root via `pnpm run <script>`:

| Command | What it does |
| --- | --- |
| `pnpm dev` | Vite dev server with the **default runtime, which is `http`** (`DEFAULT_RUNTIME_KIND` in `frontend/src/utilities/runtime.ts`) — pair it with `pnpm dev:server`, or it shows the session-token gate |
| `pnpm dev:mock` | Vite dev server against the in-process **mock** client (no Rust process needed) |
| `pnpm dev:http` | Vite dev server against the **Axum backend** (`VITE_RUNTIME=http`) — pair with `pnpm dev:server` |
| `pnpm dev:server` | `fm-server` on port 8787, auth disabled, auto-rebuild on change |
| `pnpm dev:tauri` | Dev desktop app with Gemma semantic enabled (Metal images on arm64), beside the installed release (own app data) |
| `pnpm dev:tauri:mock` | Dev desktop app with mock semantic, sharing the release's app data |
| `pnpm test` | Rust + frontend + script tests (see below to run a subset) |
| `pnpm lint` | `cargo fmt --check` + `cargo clippy --workspace --all-targets -- -D warnings` + Biome |
| `pnpm api:export` / `api:generate` | Regenerate `frontend/openapi/openapi.json` / the Orval client — never hand-edit either |
| `pnpm api:check` | Fails if either generated file is stale relative to the backend |
| `pnpm build` / `build:tauri` | Production build / packaged desktop app |

Running a single test:

```bash
cargo nextest run -p fm-application requires_confirmation_then_deletes   # one Rust test by name
cargo test -p fm-application --lib thumbnail::                          # a module's tests
pnpm --dir frontend exec vitest run src/features/panes/pane.test.ts     # one frontend test file
pnpm --dir frontend exec vitest run -t "lands the cursor on the first entry"
```

`cargo nextest run --workspace` is the full Rust suite (`cargo test --doc --workspace` separately
covers doctests, which nextest doesn't run).

**Rust toolchain:** pinned to `1.98.1` via `rust-toolchain.toml`, matching CI exactly — don't chase
build/lint differences without first confirming `rustc --version` matches. A Homebrew-installed
`rustc`/`cargo` ahead of `~/.cargo/bin` (rustup's shims) on `PATH` silently shadows this pin; a
newer local toolchain can then fail clippy lints (e.g. `result_large_err`) that don't exist in the
pinned version and that CI — which uses the correct pin — passes clean on identical code. Fix the
`PATH`, don't "fix" the flagged code. If a shell session still resolves the wrong `cargo`, prefix
one-off commands with `PATH="$HOME/.cargo/bin:$PATH"` rather than chasing the lint.

**Git hooks and their real cost:** `pre-commit` normally lints only the files staged in that commit
(rustfmt + clippy on the *owning crate* + Biome) and is fast. But `scripts/pre-commit.mjs` resolves
a staged file's "owning crate" by walking up to the nearest `Cargo.toml`, and the workspace root
`Cargo.toml` is its own manifest — so any commit that stages the **root** `Cargo.toml` (e.g. a
`[workspace.package].version` bump, which touches every crate's compiled metadata) triggers
`cargo clippy --workspace --all-targets`, a full-workspace build including `apps/fm-desktop/
src-tauri` (Tauri/wry/tao — the heaviest dependency subtree here). `pre-push` *always* runs that
same workspace-wide lint (but not the test suite — CI covers that) regardless of what's staged. On
a cold or invalidated `target/` cache either can take 20–90+ minutes. Always run `git commit`/
`git push` here backgrounded with a long timeout, never in the default ~10-minute foreground cap —
a foreground timeout kills the process and forces a retry from scratch. If two such commands run
back-to-back they'll queue behind each other for cargo's target-dir lock; that's normal, not a hang.
Use the authenticated `gh` CLI for GitHub operations; do not assume the raw `git` remote has valid
credentials. Run `gh auth setup-git` before a push when Git is not already using `gh` authentication.
If `GH_TOKEN` selects an account without write access while the authorized account is stored in the
`gh` keyring, unsetting the variable alone may not work because Copilot CLI injects its own credential
helper. Override both for that push:

```bash
env -u GH_TOKEN git \
  -c credential.helper= \
  -c credential.helper='!gh auth git-credential' \
  push -u origin "$(git branch --show-current)"
```

The empty `credential.helper` resets inherited helpers; the following helper delegates authentication
to the authorized keyring-backed `gh` account.

## Architecture

### Layering (spec §3, mechanically enforced)

```
Mithril frontend (components, state, panes, dialogs)
        │  depends only on FileManagerClient — never fetch/EventSource/Tauri APIs directly
        ├── HTTP client adapter (generated REST client + SSE)
        └── Tauri client adapter (invoke commands + channels/events)
                │
        Rust application services (fm-application: navigation, workspaces, actions,
        operations, search, metadata, plugins, settings, event publication)
                │
        Rust domain and engine (VFS providers, operation scheduler, conflict
        resolution, directory snapshots, watching, journaling)
```

Ten mandatory rules govern this boundary (spec §3, restated in
[docs/architecture/overview.md](docs/architecture/overview.md)); the two mechanically checked ones
— core engine crates must not depend on Axum/Tauri, and the `thiserror`-in-libraries/`anyhow`-in-
`apps/*` split — are asserted by `crates/fm-test-support/src/architecture.rs` against the real
`cargo metadata` graph (`workspace_architecture.rs` test). If prose and that code disagree, the
code is correct. The rest (Axum handlers and Tauri commands stay thin; DTOs aren't reused as domain
models; long-running work is a job, not a blocking call; the backend owns authoritative state;
browser and Tauri hosts must behave equivalently) are reviewed by hand at the point handlers/
commands are added — `fm-application` is the one real implementation both hosts call into.

### Application capability services

`FileManagerService` is the host-facing composition root, not the implementation home for new
backend features. Keep its public methods as thin delegation calls and put coordinating logic in a
deep capability module under `crates/fm-application/src/`. Existing seams include
`OperationsCoordinator` (scheduler, history, idempotency and conflict control),
`SearchComparisonCoordinator` (search/comparison lifecycle and sync plans), `ActionInvoker`
(core/plugin/platform action dispatch), `ChecksumCoordinator`, `FileEditorService`,
`DocxPreviewService` (bounded semantic conversion and retained package resources),
`PptxPreviewService` (bounded conversion to retained PDF), `NotesService` (notes folder setting,
session-to-runbook drafts, semantic-or-text note search, backlinks; it writes notes only on explicit
user actions — today's note, quick capture, pasted-image attachments and undoable rename/move with
link rewrite, task 0531 — while the opt-in `SessionRecords` writes assistant-session summaries to
`sessions/*.md`, task 0358), the `sendril-agent` crate (in `crates/fm-agent`, as are `sendril-llm` and `sendril-mcp`; the harness, layer 0 with no workspace
dependencies so it stays reusable: typed tools whose schemas are derived with `schemars`, a
`ToolRegistry<I>` that generates the text-protocol prompt or native tool specs, `run_turn` with
`TurnOptions` (bounded, concurrent read-only calls), a permission `Policy` (mode plus allow/ask/deny
rules, task 0391) decided before every call, `exec` through a host `CommandRunner` (opt-in, policy-gated, in an OS sandbox where the system has one; tasks 0392, 0476), host-defined interrupts `I` and host errors,
`summarize_file`, which summarises a document in a fresh model call (`SideModel`) so only the
summary enters the conversation,
a provider-neutral conversation (`Message`, `fit_messages`) that native endpoints get as
structured tool messages with call ids, plus skills: `SKILL.md` folders and notes as virtual
skills, loaded on demand with `read_skill`/`read_skill_file`, and `AGENTS.md`/`CLAUDE.md`
instructions, both read through a `SkillStore` (local disk, or a host-provided remote store);
`fm-application`'s `agent_host` maps it to providers and DTOs; chat and terminal share one
`agent_host::AgentSession`, task 0381),
the `sendril-llm` crate (layer 1, above `sendril-agent`: provider-neutral LLM requests, the reqwest
transport with bounded streaming, wire parsing and thinking-effort negotiation plus the
`model_thinking` catalogue, task 0377; saved profiles, roles, consent and host policy stay in
`fm-application`'s `llm_profiles`, which builds an `LlmProbeRequest` per call),
the `sendril-research` crate (in `crates/fm-research`, task 0574: one JSONL record format and append-only collection folders),
`Lessons` (task 0410: opt-in one-line lessons learned from recoveries, stored as notes, injected as hints and retired when they don't help; pure logic in `sendril-agent::lessons`), `ConnectionFacade`, `PluginManager`, `VaultService` (the person's own encrypted vault, file format and TOTP in `fm-vault`, task 0555;
nothing from it reaches events, logs, the index or the agent), `EncryptedFolderService` (task 0535: unlock, remembered keys and locking of Cryptomator vaults; `fm-vfs-vault` is the format and the stacked `vault://` provider, spec in docs/architecture/vault-format.md), `SemanticService`, `SemanticComponentService`, and
`SemanticLibraryService`. The photo
annotation capability (`photos/`, task 0425: incremental job with OneDrive `/delta`, XMP import,
per-field provenance, image vectors in the semantic index, text-to-photo search) is built lazily by
`PhotoComposition` and reached through one-line `FileManagerService` delegations; unconsented or
library-less hosts get a typed `photosUnavailable` rejection. Semantic capabilities are optional and lazy: their fake, local-IPC, or
managed capabilities are injected explicitly, while ordinary
`FileManagerService` construction never starts or connects to a worker. Extend the owning service
when a feature fits one of these capabilities; add a new service only for a genuinely distinct
responsibility. Do not move logic back into the facade or let capability services depend on
`FileManagerService`.

### Semantic worker boundary

`fm-knowledge` (layer 4, below `fm-application`) owns the semantic subsystem's library consent, indexing, OCR remediation and
managed-component services, the knowledge models and query language, RAG, summaries and the knowledge service; `fm-application`
re-exports its modules and keeps composition and DTO mapping (task 0378). It reaches a model only through the `KnowledgeLlm` trait
(implemented by `LlmProfileService`) and reports `KnowledgeError`, which `fm-application` maps to `ApplicationError`.
Evaluation harnesses sit behind the `evaluation` feature, which tests and examples enable (task 0379).

`fm-semantic-protocol` generates the versioned protobuf messages used by both sides of the boundary.
`fm-semantic-worker` provides the pure-Rust worker binary and local IPC client: Unix-domain sockets
on macOS/Linux and owner-only named pipes on Windows, with authenticated sessions and explicit
message, stream, concurrency, and deadline limits. Procyon retains filesystem authority and sends
only opaque tenant/library/document identifiers, structured metadata, and bounded byte streams.
Keep model/runtime selection, Zvec storage, and document conversion out of this boundary crate.
`fm-semantic-components` owns signed catalogs and the optional worker/runtime/model package
lifecycle. Its managed capability must receive a trusted catalog and host adapters explicitly;
normal construction remains inert, browser/server authority is read-only, and no concrete default
model is selected before task 0188's measurements.
`fm-semantic-library` owns durable device-library consent and its provider-neutral catalog policy.
Low-volume policy metadata uses the settings migration machinery; catalog/runtime state stays under
the semantic-data root and is coordinated with cross-process locking and a write-ahead journal.
Folder exclusions revoke query/feed scope immediately and clean derived data through resumable,
idempotent plans. Application code enumerates providers and supplies verified stable identities;
the worker never crawls paths or decides consent.
`fm-semantic-conversion` is the path-free, runtime-free document conversion engine. It accepts
bounded bytes plus trusted metadata, emits typed outcomes and structural provenance, and produces
versioned chunks whose fingerprints exclude file names and paths. `fm-application` owns the narrow
VFS bridge; ingestion and storage orchestration belong to higher semantic capability services.

### Runtime adapters (frontend)

`VITE_RUNTIME` picks the client adapter at build time: `mock` (in-process fixtures, no backend),
`http` (Axum + SSE), `tauri` (IPC + channels). All three implement the same `FileManagerClient`
interface consumed by every component — a feature that only works through one adapter is a bug
(spec rule 9). `fm-server` binds loopback-only by default and is API-only (no static file serving);
see [README.md § Running fm-server on a remote host](README.md#running-fm-server-on-a-remote-host)
for the reverse-proxy deployment pattern if that's relevant.

### Frontend state

Meiosis-style, not a general-purpose state library (see
[ADR 0007](docs/decisions/0007-frontend-state-management.md)): one state tree, actions that return
patches, `m.stream` composition. Shared state (workspaces, panes, selection, settings, connection
status) lives in the tree; components must not hold shared state locally. Don't introduce Redux/
MobX/Pinia-style stores or a second state mechanism — express new needs as new tree slices/actions.

### VFS and operations

Filesystem access goes through the `fm-vfs` provider trait (`fm-vfs-local`, `-sftp`, `-ftp`,
`-webdav`, plus the archive provider in `fm-archive`) — new location types are new providers, not
special-cased branches elsewhere. All mutating file operations (copy/move/delete/...) run through
the Rust operation engine in `fm-operations`/`fm-application` as cancellable, resumable jobs with
conflict policies — never implemented in TypeScript (spec rule 6/8; see also
[ADR 0004](docs/decisions/0004-vfs-provider-abstraction.md) and
[ADR 0005](docs/decisions/0005-operation-scheduler-and-conflict-handling.md)).

### Plugins

Restricted, resource-limited Lua sandbox (`fm-plugin-runtime`, `fm-plugin-api`) with per-plugin
diagnostics and auto-disable on repeated failure — never expose arbitrary filesystem methods,
unrestricted APIs, or native dynamic libraries as the plugin ABI (see
[ADR 0006](docs/decisions/0006-plugin-runtime-selection.md)).

### Generated code — never hand-edit

`frontend/openapi/openapi.json` (via `pnpm api:export`), the Orval-generated Fetch client under
`frontend/src/api/` (via `pnpm api:generate`), and Rust semantic-worker DTOs generated from
`crates/fm-semantic-protocol/proto/` are regenerated, not hand-edited. `pnpm api:check` fails CI
when either checked-in HTTP artifact is stale relative to the backend.

## Conventions (spec §35)

- Small, reviewable commits; no speculative abstractions not tied to a planned feature.
- Strongly typed errors: `thiserror` in libraries, `anyhow` only in `apps/*` binaries.
- Cancellation for long-running work; never test destructive operations outside temp roots.
- Preserve browser/Tauri parity — don't build a feature that only works in one host.
- No React/Vue/Svelte/Angular libraries, and no generic state framework without demonstrated need.
- Don't render large directories without virtualization; don't silently overwrite files or follow
  symlinks.
- CI: pull requests run Linux only; every push to `main` runs the macOS and Windows jobs too. Add the `full-ci` label to a PR that touches paths, packaging or native code, to run them before merging.
- Integration tests go in the crate's one `tests/it/` binary: add `tests/it/<name>.rs` and `mod <name>;`
  to `tests/it/main.rs`, never a new `tests/<name>.rs` (each one links a whole extra binary, task 0561).
  Exceptions: crates with a single test file, and `semantic_indexing` (`fm-application`) and
  `packaged_production` (`fm-semantic-worker`), which the release workflow builds by name.
- Before finishing: run `pnpm run lint` and the relevant tests; report incomplete or
  platform-untested behaviour explicitly rather than silently.
- Tests must not hardcode Unix paths or `file:///` literals. `file:///tmp/...` has no drive letter,
  so `path_from_location` returns `None` on Windows and the Windows CI job fails. Build locations
  and expected paths per platform (`#[cfg(windows)]` constants such as `file:///C:/tmp/...` and
  `C:\tmp\...`), or derive them from a temp dir. Check `windows-latest` results before calling a
  test change done; macOS runs do not catch this.

## Release process

Version is workspace-wide via `[workspace.package].version` in the root `Cargo.toml` (MSI/WiX only
accepts numeric pre-release identifiers, hence `0.1.0-1`, `0.1.0-2`, ... not `0.1.0-alpha.1`).
**Before bumping/tagging, run `pnpm run release:preflight`** (read-only; add `--tag vX.Y.Z-N`,
`--mode`, `--no-gh` as needed). It runs the workflow's own Gemma gate for the active mode and checks tag/version/immutability/on-`main`, and prints the fix command for each
failure. The desktop gate refuses any `fm-semantic-worker` closure change (crates, `Cargo.lock`
closure, toolchain; tests/benches/examples excluded) after the signed Gemma
candidate. A version bump counts too, so bump and push first and re-sign afterwards. That candidate is refreshed like this: a push to `main` that changes the closure starts
`release-semantic-components.yml` automatically (qualification only, never publishes; tag
`semantic-vX.Y.Z-auto.N`; the `plan` job skips it when the gate already passes). Once it is green,
preflight prints
`node scripts/resign-gemma-candidate.mjs --qualification-run <id>`, which
commits the manifest, pushes `main` and publishes the tag (without `--qualification-run` it
dispatches its own run). The regular semantic-enabled release includes Gemma as an opt-in model and keeps E5 as the
default. Experimental and five-gate overrides need reviewed evidence (docs/semantic-operations.md).

Flow: bump version → commit → push → re-sign Gemma from the qualification run that push starts
(it pushes a manifest commit, which is the one to tag) → wait for `main` CI green (near-instant when the PR was up to
date with `main` and fully green: `scripts/ci-reuse-gate.mjs` reuses that run for an identical tree) → tag (`vX.Y.Z-N`, matching the
Cargo version) → push tag → `release-desktop.yml` builds macOS/Windows/Linux and publishes a **beta**
(GitHub pre-release titled "(beta)", update channel `updater-beta` only; no Homebrew/Chocolatey).
Opted-in installs (Settings → Updates) receive it. After testing, run the **Promote desktop
release** workflow (`promote-desktop-release.yml`, input: the tag) to publish the same assets to
`updater-latest`, update the Homebrew tap, and attempt a Chocolatey push — no rebuild. That push has failed with an
upstream 504 on every release so far ([chocolatey/home#264](https://github.com/chocolatey/home/issues/264))
— the built `.nupkg` is still attached to the GitHub Release as a fallback for a manual push, so
treat the automated failure as a known non-blocking issue, not something to keep re-diagnosing.
