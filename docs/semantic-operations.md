# Semantic subsystem operations

The semantic subsystem is optional. Removing it leaves ordinary file management, filename search,
content search, and baseline document viewing available.

## Installation and enrolment

- `pnpm dev:tauri:mock` enables the deterministic semantic lifecycle simulator. It exercises consent,
  install, pause, migration, removal, and gating UI, but does not install a real worker, model, or
  index. The Settings screen labels this state as a development simulation.
- `pnpm semantic:bundle:dev` builds a host-platform developer bundle under
  `target/semantic-developer-bundle/<platform>-<architecture>`. The bundle contains the real worker,
  native Zvec runtime, two model packs, SHA-256 checksums, and a catalog signed by the repository's
  public development key. It is supported where Procyon qualifies a native Zvec runtime: Apple-
  silicon macOS, x86-64 Windows, and x86-64 or arm64 Linux. Intel macOS is unavailable because the
  desktop build has no qualified x86-64 macOS worker, not because upstream publishes no runtime.
- Developer artifact IDs and the catalog revision include a content-derived digest. Rebuilding
  changed worker, runtime, or model bytes therefore creates a distinct immutable artifact instead
  of colliding with an earlier bundle installed under the same workspace version.
- The semantic disk-use panel reports physical storage categories. The developer worker keeps
  normalized chunk text beside its authoritative records in the model-specific Zvec directory, so
  **Separate extracted-content cache** can remain at 0 B after successful extraction and indexing.
- `pnpm dev:tauri` (also `pnpm dev:tauri:semantic`) rebuilds that bundle and starts the debug Tauri app with it, beside the installed release. Open
  **Settings > Semantic**, review the development-only disclosure, and install the offered
  components. Enrolment and indexing still require explicit consent for each local root.
- Local OCR automation is disabled even when OCRmyPDF is installed. Release desktop builds safely
  discover only the literal `ocrmypdf` executable in absolute `PATH` entries and documented
  platform locations, run a bounded `--version` check, and accept audited stable 16.x or 17.x
  releases. **Settings > Semantic > OCR remediation** reports the canonical executable and version,
  or the exact rejection reason, before the user can opt in. Procyon never downloads OCRmyPDF.
- After opting in, Settings can queue one reported file, checked files, one enrolled root, or every
  currently reported OCR-required file. The durable single-consumer queue exposes
  queued/running/completed/failed/cancelled state and per-file success, execution failure, or
  post-OCR no-text outcomes. Disabling consent cancels work and retires the running worker so a
  later launch cannot retain stale OCR authority. The backend intersects explicit file requests
  with its own report; frontend paths never become executable commands.
- **Replace the original PDF** (task 0286) is a second, default-off opt-in under the OCR consent
  and is withdrawn whenever consent is withdrawn. While on, a successfully OCR'd PDF that is a
  local, writable, regular file replaces the original; remote providers, archive members, symlinks
  and read-only files keep using the temporary OCR copy for the index only. The worker never gains
  write authority over user files: it retains OCR output as `<sha256 of the OCR input>.pdf` in an
  owner-only host directory (`ocr-retention` under the semantic extracted-data category, passed
  through `PROCYON_OCRMYPDF_RETAIN_DIR`; changing the opt-in restarts the worker). The host
  then verifies that the output opens with lopdf and has the original's page count, and that the
  original is unchanged since before the worker read it (size and modification time before and
  immediately before the swap, plus the content digest that names the output). Only then does it
  stage the output beside the original, move the original to the system Trash or Recycle Bin, and
  rename the staged file into place; a failed swap restores the original. Every failed check
  leaves the original untouched and records a typed reason (`notLocal`, `readOnly`,
  `sourceChanged`, `pageCountMismatch`, `trashUnavailable`, `trashFailed`, ...) that Settings shows
  per file. After a replacement the file is re-ingested so the index reflects it without another
  OCR run. Retained output is single-use and is purged when a job ends.
- `pnpm dev:tauri:semantic:ocr` remains the explicit environment opt-in for the developer bundle.
  Set `PROCYON_OCRMYPDF_EXECUTABLE` when its test executable is outside `PATH`. Production managed
  workers never read that override. On macOS install OCRmyPDF with Homebrew
  (`brew install ocrmypdf`); on Linux use the distribution package; on Windows use Procyon's local
  semantic environment through WSL.
- Once a model and an LLM profile are active, the command toolbar shows a chat-bubble action. It is
  also available as **Ask your files** in the command palette and through
  `Ctrl/Cmd+Shift+F`. It always opens Ask across the
  existing library. The question and answer workspace stays prominent; generation profile, evidence
  scope, privacy disclosure, retrieved evidence, and saved conversations are expandable. The final
  row keeps **Index current folder**, **Allow model knowledge**, and **Options and privacy** together.
  Each retrieved excerpt shows its cosine-similarity score; higher values are closer matches, but
  they are not calibrated probabilities. Indexing a folder shows the same recursive estimate, retention
  disclosure, budget warnings, and explicit consent used by Settings; cancelling returns to the
  question in progress. Press **Enter** to retrieve evidence and generate an answer, or use
  **Shift+Enter** for a multiline question. Questions, evidence excerpts, and answers remain
  selectable and have copy actions. Answers render sanitized Markdown while copying preserves the
  original Markdown text. Evidence sources and answer references open the containing folder,
  select the source file, and close Ask without discarding its state. **New question** explicitly
  clears that state. Detailed root administration remains under **Settings > Semantic**.
  Citation locations are rendered as page, line, slide, or block labels rather than serialized
  provenance. Ollama profiles use its native generation endpoint with hidden reasoning disabled so
  reasoning-capable models spend the configured answer allowance on visible output; any response
  that still reaches its length limit is rejected rather than presented as a complete answer.
- **Settings > Semantic > AI summaries and answers** connects a local or cloud generation service for
  document summaries and grounded answers; semantic search itself does not need one. Select a
  provider preset and model, then review the advanced context and answer token limits. Procyon
  loads Semantic Settings in the background when Settings opens. The first discovered model is
  selected in the draft without requiring another click, but the profile must still be saved with
  the Settings Save button before Ask becomes available. Procyon suggests model-reported limits
  when available; otherwise the initial limits are conservative.
  The selectable values are caps, not a promise that the provider accepts a request of that size;
  Procyon itself caps context at 1,048,576 tokens and answers at 16,384 tokens, so there is no
  unlimited option. Existing saved profiles keep their configured limits until edited. The
  **mlx-serve** preset uses its OpenAI-compatible API at `http://127.0.0.1:11234`. A cloud profile
  requires consent for its destination host before activation.
- Local enrolments persist an opaque device/inode identity on Unix or volume/file identity on
  Windows. This lets Procyon distinguish a moved root from a different folder at the old path.
  Desktop startup safely fills this identity for legacy reachable local roots that lack it, without
  replacing existing identity evidence or changing consent, exclusions, or workspace references.

#### Developer-bundle models

The bundle offers a different model per profile, and the worker loads whichever model the host
installed and activated rather than a fixed one.

| Profile | Model | Download | Disk | Peak RAM |
| --- | --- | --- | --- | --- |
| Compact multilingual, Compact English | Deterministic token-hashing fixture | none | < 1 KiB | 8 MiB |
| Multilingual quality | `intfloat/multilingual-e5-small` | ~465 MiB | ~465 MiB installed (plus the same again in the build cache) | up to 1,600 MiB while the graph is loaded |

- The compact profiles keep a deterministic 384-dimensional token-hashing embedder. It exercises
  managed installation, authenticated IPC, conversion, ingestion, persistent vector storage,
  restart recovery, and retrieval plumbing without any download. It is not a trained model and says
  nothing about retrieval quality.
- **Multilingual quality** installs a real model: `intfloat/multilingual-e5-small`, MIT licensed,
  pinned to the immutable Hugging Face revision `614241f622f53c4eeff9890bdc4f31cfecc418b3`. It
  produces 384-dimensional unit-length vectors, accepts 512 tokens per input, and covers roughly a
  hundred languages, so a query in one language retrieves documents written in another.
- The figures above are the ones the signed catalog declares, so the installation preview, the
  free-space admission check, and this table always agree. The memory figure is the conservative
  rounded-up peak while the graph is resident, not a steady-state average.
- To switch an installed developer bundle, open **Settings > Semantic > Change embedding model**,
  select **Multilingual quality**, review the signed model identity, MIT license, and approximately
  465 MiB installation disclosure, then confirm the migration. Confirmation downloads and verifies
  the target pack without replacing the running model; activation happens only after the durable
  migration checkpoint, followed by an automatic reindex of enrolled roots. Ingestion and search
  then run real transformer inference locally on the CPU. Expect indexing to be markedly slower
  than the fixture, and the first query after a worker launch to pay a few seconds of model-load
  cost. Developer worker startup allows a bounded 30 seconds for that cold load before reporting
  failure.
- After a successful update, **Components in use** lists one active worker, runtime, and model.
  Procyon keeps the previous worker and model package locally as recovery copies; Settings places
  them in a collapsed **previous components retained** section. These copies are inactive but still
  count toward the reported semantic disk use.
- The model is applied the way E5 requires: indexed passages are embedded with the `passage: `
  prefix and search queries with the `query: ` prefix. Both prefixes are data in the installed
  model pack, so a model needing none is used unchanged. Inputs longer than the 512-token window
  are truncated rather than rejected.
- Each model owns its own catalog and vector index under the worker data root, so switching
  profiles never mixes incompatible embedding spaces. The device-local library identity, folder
  consent, exclusions, and workspace references remain stable across that switch; only the
  policy's exact model identity changes. Completing a model migration in the debug host updates
  that policy atomically under the library lock, stops the worker still holding the previous model,
  drops its connection, deletes any earlier index for the newly activated model, and then
  reconciles every available enrolled root into a clean index. Clearing an index when switching
  back prevents deleted documents or revoked roots from reappearing from stale vectors. Model
  activation is already durable at that point, so a failed restart or a failed root is logged with
  the same visibility as post-enrolment indexing rather than rolled back — check the development
  log and repeat **Include folder** for any root the log names. Unreachable roots are skipped and
  logged, and are picked up the next time they are reconciled.
- Indexes written by the earlier task-0190 layout lived directly beneath the worker data root
  (`catalog.sqlite` and `zvec/`) and were implicitly owned by the only model that existed then.
  On first launch after this change the worker moves them to `superseded-flat-index/` under the
  same data root and logs that it did. They belong to a superseded embedding space and are never
  queried again; delete that directory once you no longer want to inspect it.
- `pnpm semantic:model:fetch` downloads and verifies the pinned files on their own into
  `target/semantic-model-cache/intfloat--multilingual-e5-small/<revision>/`, reporting progress as
  it goes. `pnpm semantic:bundle:dev` calls it first and reuses that cache, so only the first build
  pays the download. Every file is checked against a pinned exact byte length and SHA-256 before it
  is accepted, and the completed pack is streamed and checked against those same pins immediately
  before its catalog checksum is signed. A mismatch fails the build rather than producing a bundle.
- Downloading happens only in that repository build script. The worker never contacts Hugging Face
  or any other network service: it reads the graph and tokenizer from the installed pack, and ONNX
  Runtime is linked into the worker executable rather than resolved from an ambient shared library.
- `pnpm semantic:model:verify` runs the real-model checks against the built bundle: offline load,
  384-dimensional unit-length output, cross-language ranking, truncation, cancellation, and an
  end-to-end ingest-and-query pass. Those tests are `#[ignore]` so an ordinary
  `cargo nextest run`/`cargo test` never depends on the download; the script sets
  `PROCYON_SEMANTIC_MODEL_PACK` from the built bundle and passes `--ignored`, and the tests fail
  loudly rather than pass silently if that variable is missing. Run `pnpm semantic:bundle:dev`
  first.
- The debug host performs one bounded indexing pass immediately after enrolment. If worker or
  provider indexing fails, consent remains enrolled and its reconciliation generation stays
  unchanged; inspect the development log, correct the reported problem, then repeat **Include
  folder** to retry without removing the root.
- Release desktop builds embed the signed catalog and production public key, then inject a
  `ManagedSemanticComponentCapability`. The catalog is local installer metadata; worker, runtime,
  and model payloads remain optional release assets and are downloaded only after the user reviews
  the exact disclosure and consents. Ordinary startup performs no semantic network request and
  launches no worker.
- Each worker launch resolves the current active generation again and verifies the installed
  worker, runtime, and model bytes against the signed catalog. Missing, stale, tampered, or mixed
  generations fail closed. Intel macOS keeps semantic installation unavailable because Procyon has
  no qualified x86-64 macOS worker for the pinned Zvec release, but the universal desktop
  application continues to provide ordinary file-management features.
- Desktop-managed builds install only packages from the signed catalog. The preview reports exact
  package/model identity, download bytes, disk/RAM estimates, and the filesystem authority used.
- Before enrolment, estimate eligible files, extracted text, vectors, and any missing model bytes.
  `StorageAdmission` rejects the operation unless the configured free-space reserve remains.
- Server deployments use administrator-provisioned components, local-only enrolment policy by
  default, and hard tenant quotas. A tenant quota failure does not alter another tenant's catalog.
- An operator can instead attach `fm-server` read-only to the desktop app's library on the same
  machine with `--semantic-desktop-profile <profile>` (`FM_SERVER_SEMANTIC_DESKTOP_PROFILE`, or
  `semanticDesktopProfile` in the config file). The server must bind to loopback and keep
  authentication enabled, or it refuses to start. It runs as the same OS user, joins the desktop's
  already-running worker with the owner-only launch secret, and serves the device library as the
  device principal. It never launches, restarts, or stops that worker. It never enrols, excludes,
  reconciles, or migrates, and it never writes shared vocabularies or saved conversations. Loading
  the library may complete a pending journal record under the cross-process lock, exactly as the
  desktop would. The library reports `unavailable` while the desktop has no active model or
  consented library, and while any enrolled folder lies outside the server's `--root` set or cannot be
  resolved (missing, unreadable, or replaced by a symlink that escapes the roots). Citation and
  source resolution additionally check the resolved file against the current `--root` set and
  return 403 outside it.
- Enrolment never occurs from a search. Roots require explicit recursive consent and remain
  independently excludable.

### Publishing a production component pack

The release workflow produces a separate semantic component set and signed catalog for each
supported target. A release input artifact has this fixed layout:

```text
catalog-input.json
artifacts/
  <content-addressed worker artifact ID>
  <content-addressed Zvec runtime artifact ID>
  <content-addressed model artifact ID>
```

`catalog-input.json` is a `ProductionCatalogManifest`. Its embedded managed-component catalog
records each payload's credential-free HTTPS distribution location, SPDX license and notice, exact
download/installed/RAM bytes, SHA-256, target, protocol, runtime requirements, and index schema.
The production wrapper adds an immutable public source URL and source revision for every artifact,
plus one exact worker-protocol/index-schema/converter/chunker/embedding-preprocessing/tokenizer/model identity. Production
IDs use the `procyon.semantic.*` component namespaces and include target, package version, and a
SHA-256 prefix; development IDs and the public developer key are never accepted as release trust.

1. Build worker/runtime artifacts for macOS arm64, Windows x86-64, Linux x86-64, and Linux arm64,
   and publish immutable payloads through a catalog-ID-only artifact source. Intel macOS is an
   explicit exception: 0.8.1 publishes an x86-64 macOS runtime, but Procyon has not qualified that
   target, so it receives no payload. Unsupported hosts fail closed instead of receiving another
   target's payload. Do not accept user-supplied download URLs.
2. Evaluate the exact model revision and package set against the task-0188 baseline, then assemble
   `catalog-input.json` from the build outputs. The release tool enumerates the exact payload set
   and recomputes each file's length and SHA-256 before signing, so an unknown, missing, truncated,
   oversized, or changed file fails closed.
3. Invoke the reusable `.github/workflows/sign-semantic-catalog.yml` workflow from the release
   payload job. Store the base64-encoded raw 32-byte Ed25519 seed only as the protected
   `desktop-release` environment secret `SEMANTIC_CATALOG_SIGNING_KEY_BASE64`. Store the matching
   public key as `SEMANTIC_CATALOG_VERIFYING_KEY_BASE64`; release builds convert that public value
   to `PROCYON_SEMANTIC_CATALOG_VERIFYING_KEY_HEX`. The workflow writes both keys only below
   `RUNNER_TEMP`, restricts the private file to mode 0600, never places key material in command
   arguments or generated files, and removes the files in an `always()` step.
4. The signing job runs `pnpm semantic:catalog -- sign <input> <artifacts> <output>`, then performs
   an independent public-key-only
   `pnpm semantic:catalog -- verify <catalog> <signature> <artifacts> <public-key>` pass. Signatures
   cover RFC 8785 canonical JSON even though `catalog.json` is emitted as stable pretty JSON.
5. Construct `ComponentManager` with the platform app-data root and inject
   `ManagedSemanticComponentAdapters` for artifact reads, free-space checks, activation probing,
   indexing pause, worker quiescence, and authoritative index removal. Pass the resulting
   `ManagedSemanticComponentCapability` to `FileManagerService::with_semantic_component_capability`
   in the desktop host.
6. Publish the platform payloads in a dedicated immutable `semantic-v*` component release, never
   inside or rebuilt by a base desktop release. The component release exposes each
   content-addressed worker, Zvec runtime, and deduplicated model pack as its own asset, plus
   `semantic-catalog-<target>.json` and `.sig` for each target. Target-independent model bytes are
   published once; conflicting bytes under one immutable ID fail the release.
   Run protocol negotiation, real-model activation, component lifecycle, tamper, low-disk, and
   hardware smoke tests before publication.
7. Preserve the platform's existing release policy. macOS worker and runtime payloads are signed
   with the same Developer ID Application identity as the desktop application, submitted together
   to Apple's notary service, and verified before upload. Windows payloads remain unsigned only
   while the base Windows installer is also explicitly unsigned under task 0063; adding
   Authenticode to that release path must cover semantic executables too. Linux uses the same
   unsigned-release policy as the AppImage and Debian packages. Mac App Store builds must bundle
   executable capabilities or keep them unavailable; they may not download executable packs.

The production identity contract pins `intfloat/multilingual-e5-small` at revision
`614241f622f53c4eeff9890bdc4f31cfecc418b3`, tokenizer
`xlm-roberta-sentencepiece.614241f6`, converter
`docling-pdf/2086014+baseline/16`, chunker `structural/3`, worker protocol 1, and index schema 2.
This converter revision (task 0349) moves Docling to 2.86.14 and HTML conversion to html5ever with
Readability-style main-content extraction; it invalidates derived PDF and HTML vectors. By the
maintainer's decision the Docling update is re-signed through the automatic qualification without a
new measured evaluation, as earlier Docling updates did not change retrieval quality measurably.
The previously recorded `docling-pdf/1036000+baseline/2` evaluation remains historical evidence,
not approval for this revision.
Manual dispatches of `.github/workflows/release-semantic-components.yml` qualify components against
their final `semantic-v*` public URLs without publishing them. The run emits a reviewable lock with
the exact run ID, source revision, evaluation fingerprint, catalog revisions, and
catalog/signature hashes. After that lock is reviewed and committed as
`docs/evaluations/semantic-component-release-v1.json`, a publication dispatch downloads the exact
artifacts from the named qualification run, verifies every payload against the signed catalogs and
lock, and creates the component release without rebuilding.

#### Re-signing the opt-in Gemma worker candidate

Desktop releases refuse an opt-in Gemma manifest whose `sourceRevision` predates any change
to the worker build inputs (`verifySemanticWorkerSource`).

**One command:** on a clean, pushed `main`, run
`node scripts/resign-gemma-candidate.mjs`. It does steps 2–5 below:
qualifies the candidate on HEAD, re-runs only flaky failed jobs (bounded), builds and commits the
manifest, pushes, and publishes the already-qualified run under the same immutable tag. It exits
early when a published candidate already covers the worker inputs. If the manifest was pushed
but publication did not complete, it retries publication from the recorded run. The model approval carries forward: `approvedBy` and `approvedAt` carry over from the current manifest, and a model change
goes through `prepare-opt-in-gemma-manifest.mjs` instead. `--tag` overrides the next `semantic-v*` tag; `--qualification-run <id>`
resumes from a qualification run that already succeeded, including the one a push to `main`
starts automatically when worker build inputs change (its `semantic-v*-auto.N` tag is taken from
the candidate, and the candidate may predate HEAD as long as no worker input changed since).
`pnpm run release:preflight` tells beforehand whether a desktop tag would pass and which command
fixes it. Afterwards, tag the desktop release on the
printed commit.

The manual steps, if the script cannot be used:

1. Land the worker changes on `main` (this commit is the new `sourceRevision`).
2. Dispatch `release-semantic-components.yml` on `main` with a new immutable `release_tag`
   (for example `semantic-v0.7.1`), `qualify_gemma=true`, and no `qualification_run_id`. Note the run ID.
3. Download the `semantic-component-candidate-<sha>` artifact and run
   `node scripts/prepare-opt-in-gemma-manifest.mjs <semantic-component-release.json>
   <model-revision> <approver> <UTC-time> docs/evaluations/semantic-gemma-opt-in-v1.json`.
4. Commit that manifest to `main`, touching no worker build inputs.
5. Dispatch the same workflow on `main` with the same `release_tag`, `qualification_run_id=<run>`,
   and `publish_opt_in_gemma=true` (needs `SEMANTIC_RELEASE_QUALIFIED=true`).
6. Tag the desktop release on a descendant of the new `sourceRevision`.

`SEMANTIC_COMPONENTS_RELEASE_QUALIFIED` gates that publication path.
`SEMANTIC_RELEASE_QUALIFIED` separately controls whether a tagged desktop build fetches and embeds
the already-published locked catalog. Desktop release jobs never build, sign, qualify, or publish
semantic payloads, so component and application failures do not propagate across release
boundaries. The developer bundle
packs the same real multilingual model for local testing, but remains development-only. It
is platform-specific and may be copied as a complete directory to another developer using the same
OS and architecture. The recipient must use a debug build and point
`PROCYON_SEMANTIC_DEVELOPER_BUNDLE` at that directory. Its signing key is public, so the signature
only tests catalog verification; it establishes no publisher trust. Never redistribute it as a
production component pack. Remove it by uninstalling the semantic components in Settings and
deleting the copied bundle directory after the app exits.

#### Structured Knowledge Search release visibility

Structured Knowledge Search is gated separately from the semantic component pack, because its
release question is retrieval quality rather than artifact distribution. Tagged and dispatched
desktop builds compile the feature's production visibility from the protected repository variable
`KNOWLEDGE_SEARCH_RELEASE_QUALIFIED`, which must be exactly `true` or `false`. Only an exact `true`
compiles
`PROCYON_KNOWLEDGE_SEARCH_RELEASE_QUALIFIED=true` into the build; an absent, empty, or `false`
variable fails closed, and any other value fails the release rather than qualifying it silently.
The checked-in `docs/evaluations/knowledge-retrieval-v1.json` remains the authoritative quality
assessment and may still record `decision: "noGo"`. In that case an exact `true` is an explicit
release-owner decision to expose the feature as experimental; it does not reclassify or overwrite
the evidence. The report remains bound to the checked-in corpus and a fingerprint of the
release-critical planner, retrieval, and index sources. Only the qualified-release gate
(`scripts/check-knowledge-search-preconditions.mjs`) requires that fingerprint to match the current
sources; ordinary tests check the report's internal consistency and that a fresh run reproduces its
metrics, so unrelated edits and version bumps do not require regenerating it.

An unqualified release build reports `fullText`, `semantic`, and `answerGeneration` as unavailable,
so the surface is hidden, and the backend refuses knowledge planning, search, and answers with
`providerUnavailable` before any request reaches the worker. Hiding the entry point is never the
only control, and an optional answer capability can never make an unqualified search visible.
Debug, developer, and test builds - including `pnpm dev`, `pnpm dev:server`, `pnpm dev:tauri`, the
mock runtime, and every automated test - stay fully usable without any qualification. A local
release build can be qualified deliberately by compiling it with
`PROCYON_KNOWLEDGE_SEARCH_RELEASE_QUALIFIED=true`; the decision is compile-time only, so no runtime
setting on an installed application can turn the feature on.

A candidate that exposes the feature runs the supported-platform full-text index preconditions on
each release runner before it builds
(`node scripts/check-knowledge-search-preconditions.mjs`). The script first verifies the repository
report unless the workflow records the explicit experimental override, then verifies the Zvec
full-text schema, its one-way migration from a vector-only collection, interrupted-migration
rollback and publication after a restart, derived-collection rebuild, and committed-write recovery.
Those tests are behind the `zvec` feature and are therefore not covered by the ordinary workspace
test run. To roll back, set `KNOWLEDGE_SEARCH_RELEASE_QUALIFIED` to `false` before the next release;
installed builds are unaffected because the decision is compiled per build.

#### Rotation, retention, rollback, and revocation

- **Routine rotation:** generate a new Ed25519 key offline, place only its base64 public key in the
  protected environment variable, and release an application that trusts it before using the new
  private seed. During a planned overlap, publish catalogs signed by both generations as separate
  immutable release assets; never overwrite a catalog or reuse a revision. Remove old trust only
  after every supported application line has an upgrade path.
- **Artifact retention:** retain every payload referenced by the current catalog and the immediately
  preceding catalog for at least the full supported rollback window. Content-addressed IDs make
  retention unambiguous. Garbage-collect only payloads absent from both retained catalogs and from
  supported installed states.
- **Rollback:** republish or select the previous immutable catalog and its unchanged payloads. The
  managed installer verifies the old signature and checksums and retains the last working worker
  during activation. Never edit a signed catalog in place; a metadata correction is a new revision.
- **Emergency revocation:** remove the compromised payload and catalog from distribution, disable
  semantic installation in the release channel, and publish a new application/catalog revision
  that omits the revoked artifact ID. If the signing seed may be compromised, rotate the embedded
  public key and ship that application update before resuming distribution. Existing signed
  catalogs are intentionally immutable and cannot be remotely rewritten, so the incident record
  must list affected catalog revisions and minimum safe application versions.
- **Reproducible local verification:** download `catalog.json`, `catalog.sig`, the `artifacts/`
  directory, and the 32-byte public key from independently authenticated release sources. Run
  `pnpm semantic:catalog -- verify catalog.json catalog.sig artifacts public-key.bin`. Success
  prints only the catalog revision; any signature, compatibility, file-set, length, or SHA-256
  mismatch exits non-zero. Re-running `sign` with the same manifest, payloads, and protected seed
  produces byte-identical `catalog.json` and `catalog.sig`.

## Diagnostics and privacy

Default logs include only opaque IDs or hashes, stage, timing, counts, component/model/profile
identities, and redacted error categories. They exclude queries, excerpts, filenames, prompts,
responses, credentials, headers, and HTTP bodies. A sensitive capture is local, previewed,
category-scoped, and expires after at most 15 minutes.

Private release qualification scans application, worker, installer, diagnostic, crash-equivalent,
and command evidence for unique sensitive canaries. The scanner is binary-safe, recognizes common
text encodings and path/transport transformations, retains only categories and hashes, verifies
the post-scan evidence manifest, and deletes an authorized capture before upload. Any leak,
unreadable path, symbolic link, stale capture, or evidence change fails the target job.

Remote LLM requests always show their profile, locality, scope, minimized metadata, and exact
content preview before transmission. The semantic worker itself has no network authority.

## JSONL feeds and vocabulary themes

A single `.jsonl` file can be enrolled from its context menu with a chosen field mapping, and the
Themes view can group documents by an imported SKOS vocabulary. See
[vocabulary-themes.md](vocabulary-themes.md) and the Dutch example
`docs/examples/subversieve-themas-nl.skos.json`.

## Optional SKOS starter vocabularies

**Find Files > Find by concept** offers six opt-in English-language excerpts:
**Climate and renewable energy** from GEMET 4.2.3; **Natural sciences**, **Information technology**,
**Psychology**, and **Defence and military engineering** from the UNESCO Thesaurus; and
**Sustainable agriculture and food systems** from FAO's AGROVOC. These are
selections of real SKOS concepts, not complete copies of any thesaurus or generic taxonomies.
The defence excerpt is limited to those UNESCO subjects, not a military-wide vocabulary.
Each concept retains its original stable URI; only links between included concepts are retained.
The picker shows source, snapshot/version and license; selecting one does not import or attach it.
**Settings > Semantic > Concept vocabularies** is for importing your own `procyon-skos-1` JSON
and managing imported vocabularies. Imported vocabularies also appear in the picker without
attachment. Attachment remains available for the separate annotation and review workflows.
Locally extracted terms enter the review queue of an existing vocabulary; they do not create a
SKOS source or become authoritative automatically. The Find by concept tab is visible only when
semantic components are enabled and the active workspace has an indexed document in an available
root. The vocabulary selector defaults to **All vocabularies**; choose one to filter the concept
choices without importing or attaching it. Type a label and select a bundled or imported concept
(recent selections appear before typing). This runs a similarity search of indexed document chunks
across the active workspace regardless of which vocabulary supplied the query concept;
**Current folder only** is an optional checkbox. Results are *related to* the concept, not authoritative
concept assignments. The query embeds the label and English definition when available.
The adapted UNESCO excerpts include reviewed AI-enriched definitions for concepts without
source definitions. For other concepts without definitions (including imported vocabularies),
the query uses the source's English scope note (if any), retained broader-concept labels,
and the vocabulary topic as contextual search text. That fallback does not add SKOS definitions.
**Save as smart folder** pins this similarity search in Smart folders using
the selected label and definition as a snapshot; the saved query also retains the vocabulary ID
and stable concept URI as source provenance, not as an exact-concept filter. The suggested name uses
the preferred label and a short source name (for example, `Mental stress (UNESCO)`). Search shows
progress without resizing the dialog while the request starts, a visible error if it fails, and
opens a results tab even when no documents match. An empty tab names the concept and displays
`No matches`; the search does not assign labels to files. Recreate the saved search if the
concept's text changes. Only indexed/authorized documents can appear.
Previously saved exact-concept folders remain readable, but are not created by this discovery
flow; they require separately published concept annotations to return documents.

The [GEMET 4.2.3 RDF export](https://www.eionet.europa.eu/gemet/en/exports/rdf/4.2.3)
is © European Environment Agency (EEA), licensed
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
The [AGROVOC core RDF export](https://agrovoc.fao.org/latestAgrovoc/agrovoc_core.rdf.zip)
is © Food and Agriculture Organization of the United Nations (FAO). Its
[official catalog resource](https://data.apps.fao.org/catalog/api/3/action/package_show?id=agrovoc-release)
specifies [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); the
[FAO database terms](https://www.fao.org/contact-us/terms/db-terms-of-use/en) also require
attribution and prohibit implying endorsement or using FAO data to promote a commercial product.
The adapted excerpt is attributed as: FAO. 2026. AGROVOC: AGROVOC core RDF.
Accessed on 12 October 2026. https://agrovoc.fao.org/latestAgrovoc/agrovoc_core.rdf.zip.
Licence: CC BY 4.0. No FAO endorsement is implied.
The [UNESCO Thesaurus RDF export](https://vocabularies.unesco.org/exports/thesaurus/latest/unesco-thesaurus.rdf)
is © UNESCO, licensed [CC BY-SA 3.0 IGO](https://creativecommons.org/licenses/by-sa/3.0/igo/).
The adapted UNESCO excerpt JSON files in `frontend/src/features/settings/skos-starters/`
are distributed **under CC BY-SA 3.0 IGO**, not under Procyon's code license; no UNESCO endorsement
is implied. Adaptations retain English labels only, filter relationships to selected concepts,
convert RDF to `procyon-skos-1`, and fill missing English definitions with AI-enriched
descriptions reviewed for RAG by Procyon. **The added descriptions are not authored or endorsed
by UNESCO.** This derivative/enrichment disclosure appears once per vocabulary in its metadata
and in the concept picker on selection, rather than on every definition. Original concept
URIs and source-supplied definitions are retained. The reviewed additions live in
`scripts/unesco-enriched-definitions.json`, separate from the pinned source and applied
deterministically by `scripts/generate-skos-starters.py`; unknown or missing entries fail
regeneration. The source has no immutable versioned download URL: the
bundled snapshot was retrieved 2026-10-11, its concept scheme reports modification date
2026-08-31, and its exact bytes are pinned by SHA-256 in `scripts/generate-skos-starters.py`.
If UNESCO updates `/latest/`, regeneration deliberately fails until the snapshot and provenance
are reviewed and refreshed.

The script selects the UNESCO `mt2.75` natural-sciences members (53 concepts), `mt5.40` and
`mt5.45` information-technology members (98), and `mt4.10` psychology members (53).
For defence and military engineering it selects two narrower levels from UNESCO `concept2877`,
`concept613`, and `concept652` (16). The GEMET excerpt selects two narrower levels from
`concept/1471` and `concept/15271` (17). The script verifies the official download checksums and
supports `--check` to compare bundled JSON content to pinned sources (format generated JSON with
Biome before committing). Original RDF downloads are not bundled; the attributed excerpts work
offline at runtime.

The AGROVOC excerpt selects 23 official concept URIs in sustainable agriculture, food security,
climate adaptation, biodiversity, water and soil stewardship, and food systems. It preserves
English labels, 23 source definitions, available scope notes, and only relations among selected
concepts. The official archive's metadata reports `2026-10-07T10:12:36Z` as modified; its
`/latestAgrovoc/` URL is mutable, so `scripts/generate-skos-starters.py` pins the exact ZIP SHA-256
(`5212f7b1e173a61ad14d966ee9feea4a6f9a49aa5f906ca667cedb33703f1568`) and fails
on a later release until reviewed. The source RDF contains one XML-invalid control byte in a
Chinese definition; only that byte is removed while streaming the pinned ZIP for extraction.
The original archive is not shipped, and that unrelated definition is not included.

The separate `erikvullings/rag` project's task 0103 builds project-specific SKOS-like terms
from its indexed chunks. It does not ship an external generic SKOS dataset that can be reused
here; its older task 0026's military/research predicate groups are extraction predicates, not a
published SKOS thesaurus. Further evaluated sources were not bundled:

- [EuroVoc](https://op.europa.eu/en/web/eu-vocabularies/dataset/-/resource?uri=http://publications.europa.eu/resource/dataset/eurovoc)
  has a versioned SKOS export (4.24 in the EU catalog) marked `COM_REUSE`, linking to
  [Decision 2011/833/EU](http://data.europa.eu/eli/dec/2011/833/oj). Its exact reuse notice
  and an appropriate compact cross-domain selection need review before redistributing an excerpt;
  the catalog's license identifier is **not** asserted here to be CC BY 4.0.
- [ESCO](https://esco.ec.europa.eu/en/use-esco/download) offers RDF/TTL and other downloads,
  but the current portal requires a request/email and an independently verified current
  version and redistribution notice before a reproducible bundle can be made.
- [MeSH](https://www.nlm.nih.gov/databases/download/mesh.html) has RDF with
  [NLM redistribution terms](https://www.nlm.nih.gov/databases/download/terms_and_conditions.html)
  requiring attribution and disclosure when data is not current; its bespoke terms need review
  before shipping a fixed excerpt.
- [APA Thesaurus of Psychological Index Terms](https://www.apa.org/pubs/databases/training/thesaurus)
  is commercial. No officially redistributable SKOS export has been verified; it is not bundled.

## Backup and recovery

Ordinary backup includes enrolment policy/exclusions, exact model manifest identity, profile
metadata without secrets, SKOS sources/accepted edits/review decisions/attachments, and saved
conversation/citation pins. Zvec indexes, extracted chunks, embeddings, generated summaries, and
concept annotations are rebuildable and may be omitted.

Whole-library exports use schema version 1, stable entry names, SHA-256 checksums, and an explicit
plaintext-content warning. Import rejects unknown schema versions, unsafe names, and any checksum
mismatch before applying data. Encrypt exported files with the platform's storage controls.

After a crash, reopen the authoritative catalogs first, recover or roll back incomplete journal
transactions, then resume deletion and ingestion jobs. A damaged or incompatible derived index is
quarantined and rebuilt from authoritative state; never reinterpret vectors under a different
model-space fingerprint.

When an upgraded worker opens the active model's index and finds that its records were produced by
a superseded source pipeline — only the converter, chunker, or embedding-preprocessing version
differs — the worker discards that model's index directory before serving anything, logs the
differing fields, and starts empty. The desktop's startup reconciliation re-feeds every enrolled
root, so search becomes available immediately and fills in as reindexing progresses. The discard is
a rename to `<index>.superseded-pipeline` followed by removal, and the next launch finishes an
interrupted removal. Other models' indexes, enrolment, consent, and settings are untouched. Any
difference in model revision, tokenizer, dimensions, distance, or normalization is never discarded
automatically: the worker still refuses to start with a migration requirement so a wrong embedding
space cannot be reused or silently destroyed.

## Evaluation and change control

The local evaluation suite stores query/relevance judgments on device and computes file recall@k,
chunk recall@k, mean reciprocal rank, and binary nDCG@k. It performs no telemetry. The repository
fixture covers multilingual recall, near duplicates, boilerplate diversity, structural citations,
incremental edits, summaries, scope isolation, unavailable sources, and concept labels.

Interactive Ask applies both an absolute cosine-similarity floor (`0.84`) and a relative floor
(`0.02` below the strongest in-scope extracted chunk). A 2026-09-06 local multilingual-E5
calibration against the enrolled TRIZ corpus observed a `0.872` peak for the SU-fields query and a
`0.826` peak for the unrelated negative-control query "How do I bake a sourdough croissant on
Mars?". The previous `0.25` floor retained 14 and 16 excerpts respectively; the calibrated policy
retains the close SU-fields evidence and rejects the negative control. This is a retrieval-policy
change only: it requires no reindexing and has no storage impact.

Chunking itself is structural, not embedding-driven semantic segmentation. Converters retain
paragraph, heading, page, slide, sheet, and section structure; the chunker packs compatible adjacent
units toward a 400-token target without crossing incompatible top-level boundaries or section
paths. A heading starts a new chunk and becomes the final element of that chunk's section path. The
full section heading hierarchy is prepended to the chunk content used for embedding and is preserved
for evidence display.

Changes to model, chunker, converter, index, grouping, summary selection, or labelling threshold
require a before/after `EvaluationChangeReport` with distinct fingerprints, the same cases/cutoff,
an explicit migration description, and signed storage impact. Generated-answer fluency is not an
evaluation metric.

The exact-production task-0188 runner is part of the production bundle smoke:

```bash
node scripts/smoke-semantic-production-bundle.mjs \
  target/semantic-production-release/<target> \
  --evaluation-report <private-output>/semantic-production-evaluation.json
```

The evaluation option is stricter than an ordinary package smoke. It requires the retained Zvec
and, where applicable, ONNX Runtime qualification records to verify with production trust, then
launches the content-addressed worker against only the packaged native loaders and model. It builds
an isolated library from the checked-in generated corpus, ingests through the production converter,
structural chunker, multilingual embedder, SQLite catalog, and native Zvec index, and queries every
case with the `0.84` absolute floor, `0.02` relative window, and production document/chunk caps.
Runtime execution sets offline model flags and unusable loopback proxy endpoints; the worker has no
telemetry or download path.

Per-target reports contain only opaque case, file, chunk, source, artifact, and provenance
identities plus scores and aggregate metrics. Queries, excerpts, and source text remain in the
repository-owned corpus and are not copied into private evidence. The release workflow aggregates
all four supported-target reports into its private Actions artifact. The checked-in
`docs/evaluations/semantic-production-v1.json` remains a structurally valid NO-GO template until
those private artifacts and every unrelated task-0198 criterion are reviewed. A release that sets
`SEMANTIC_RELEASE_QUALIFIED=true` must pass
`node scripts/check-semantic-release-preconditions.mjs`; changing the variable cannot override a
stale, tampered, partial, non-production, or blocked report.

Passage and query embeddings use Unicode default case folding before their model-owned `passage:`
or `query:` prefix is added. The preprocessing identity
`unicode-default-case-fold/1` is part of the signed production pipeline, embedding cache keys,
library manifests, and the active-index marker. Upgrading from the legacy `preserve-case/1`
identity discards and rebuilds the derived embedding index from preserved source content; display
text and lexical/full-text content are not rewritten. Exact or quoted terms remain an explicit
full-text/hybrid-search concern rather than a hidden casing signal in semantic ranking.

Without a configured answer provider the runner records deterministic offline citation precision
and recall over authorized, structurally attributable evidence. Generated-answer citation
correctness remains `null` and release-blocking rather than being inferred from retrieval or
fabricated as a pass.

## Storage and unsupported formats

Storage diagnostics aggregate authoritative measurements by enrolled root and detected format,
separating active bytes from bytes pending cleanup. They do not trust caller-supplied totals.
Baseline conversion supports plain text, source code, Markdown, HTML, EPUB, DOCX, PPTX, XLSX, and
CSV. EPUB conversion follows the package manifest and spine in reading order, indexes only readable
XHTML/HTML content, and ignores bundled images and other media. Font-only obfuscation does not block
readable text, while encryption of a spine document is reported explicitly. Because EPUB is
reflowable, evidence uses chapter and source-line provenance rather than synthetic page numbers.
JSON Lines (`.jsonl`, `.ndjson`, `application/x-ndjson`) has no file-size limit. The converter
streams it through a bounded window of whole lines, and indexing feeds the worker one window at a
time: the host splits the file into windows of at most 4 MiB / 10,000 lines (so a window never
reaches the unit or output budgets), and each window is an ordinary bounded document with its own
occurrence, a document id derived from the file's streamed SHA-256 plus the window index, and the
window's true first line number and byte offset. The file is read twice (a hashing pass, then a
feeding pass that verifies the digest, so a file that changes mid-index is retried rather than
half-published). An edited file re-publishes every window atomically per window, and any window of
the new version prunes windows a shorter version no longer has. The per-document source ceiling
(64 MiB buffered, library `maxSourceBytesPerDocument`) does not apply to JSON Lines; the cumulative
library budgets still do. One record becomes one unit: summary and text form the body, while title,
channel and date are carried once in the section path. Data URIs and long base64 values are
omitted, records without known fields keep short string fields (values repeated unchanged from the
previous record are not re-emitted), and unusable lines are skipped with typed warnings carrying
their line number; per-window skipped/empty/truncated counts are reported as coverage details in
the indexing report and logged. Evidence cites the record's absolute 1-based line number and byte
offset. A line longer than 16 MiB is skipped and reported, never carried.
PDFs with an extractable text layer use the deterministic, pure-Rust Docling Adapter by default,
with the original `lopdf` implementation retained for recoverable fallback. Docling heading nodes
become section paths and its page-furniture nodes are excluded from chunks. The deterministic
extractor does not guess headings that the PDF text layer does not identify, and the baseline
fallback preserves paragraphs and page provenance without synthesizing heading hierarchy; those
results therefore display page links without a section title. Image-only PDFs are excluded from
semantic indexing with actionable OCRmyPDF guidance; they are not
counted as retryable ingestion failures. When local OCR is explicitly enabled, only that
`NoTextLayer` outcome invokes OCRmyPDF. Procyon copies the bounded bytes into a private temporary
directory, passes neither the provider path nor credentials, gives the child only an allow-listed
environment, runs it with `--jobs 1` so OCRmyPDF does not start one memory-heavy page worker per CPU,
enforces the remaining conversion
deadline, terminates the complete OCR process group
on cancellation, and removes input, output, and OCR scratch files on every exit path. Successful
output is converted again by deterministic Docling (with baseline extraction retained for OCR
text-layer encodings Docling cannot yet read) before publication. Successful remediation removes
only those requested files from the backend's OCR-required report; failures remain visible for a
later retry. Unsupported, encrypted, malformed, and over-budget documents remain visible as typed
skip or omission reasons. Browser/server mode exposes OCR as unavailable and has no OCR mutation
routes. A PDF whose page content cannot be decompressed within the page limit reports the
unreadable page and limit instead of incorrectly offering OCR guidance.
If any selected PDF page fails conversion, baseline and optional ML conversion fail that
replacement instead of publishing only readable pages. The prior complete generation remains
searchable, and the failed job names the unreadable page. This does not make pages with no
extractable text searchable or lift the 64 MiB production source limit.

PDF bibliographies are classified as navigation too. A References/Bibliography heading (structured
conversion) or a bare "References" line (text layer, which has no headings) opens a run whose
entries, wrapped fragments, and merged entry blocks are back matter, so they rank at the same
quarter weight as contents lines; the run ends at the first prose paragraph or next heading.
Bibliography text stays searchable.

PDF text-layer conversion removes whitespace-delimited dot leaders of at least four dots before
embedding and labels the affected blocks (and recognized Contents sections) as navigation;
ordinary three-dot ellipses in prose remain unchanged. Knowledge fusion and file-primary semantic
ranking weight these navigational hits at one quarter of their normal score, **not** zero: a
contents entry can still guide a search when no stronger body passage is available. Previously
indexed PDF evidence is also cleaned and deprioritized at retrieval, but its stored vectors retain
their original text until that PDF is reindexed. An open Knowledge tab refreshes answer/profile
availability after Settings closes, so saving a local Ollama generation profile reveals Ask without
discarding inspected search results; merely selecting its preset in the Settings editor does not
activate generation. Removing generation availability disables Ask without hiding Search. The
docked Ask location remains discoverable when there is no saved profile, with a Settings action
explaining that a model must be chosen and its profile saved. PDF excerpts render as selectable text,
decode HTML entities without interpreting markup, and open validated web links using the host's
external-browser adapter. Already-indexed PDF excerpts repair a narrowly identified space in
Elsevier DOI links for display; newly derived embeddings use that repair only after the updated
converter is installed and the PDF is reindexed. Answer generation shows a circular activity
indicator and a cancellable status without moving keyboard focus to the answer when it completes.

Local embedding work is checkpointed in small durable batches. Interrupted ingestion reuses those
vectors without exposing them to search until the complete document generation is published.
Publication respects Zvec's 1,024-document write limit, and one document that exceeds the
five-minute ingestion fail-safe is recorded as failed without aborting reconciliation of the rest
of the enrolled root. Source conversion remains bounded at 64 MiB per document; the larger
synthetic PDF evaluation fixture does not raise that host, IPC, or production conversion limit.
An off-by-default development worker built with `experimental-large-pdf` instead
negotiates a PDF-only 200 MiB source stream and converts it from an anonymous
spool in a supervised child. With an image-enabled Gemma library, a separate
child stages bounded page-cited extractable rasters on anonymous temporary storage,
including distinct images on the same page. The ingestion pipeline embeds
them one at a time into the same atomic text/image generation. Image-only pages
beyond reusable rasters, inline images and unsupported encodings fail the replacement
rather than silently publishing partial coverage. A separate development-only
`experimental-pdf-render` feature can load a PDFium library strictly beside the
supervised worker binary and render an otherwise unsupported page as a bounded
whole-page JPEG. Its provenance distinguishes a rendered page from an embedded
image; the resulting vector still requires immutable Gemma image consent. For
ordinary small-PDF ingestion, an inline figure on a text page is reported as
missing visual evidence without mislabeling its searchable text as absent.
The default production worker still excludes both experimental PDF features.
An explicit Gemma-only PDF-render qualification recipe can now build a worker
with the features, sign a target-specific PDFium loader and its separate
complete license-notices artifact into the semantic catalog, and assemble the
verified payloads beside the worker. On macOS the loader joins the Developer ID
signing and notarization submission. This is **not** installed or release-qualified
on all four targets. A qualification-only packaged-worker smoke requires a
bounded `pdfPageRender` JPEG from a one-page synthetic non-reusable scan and
compares the bundled license terms with the pinned target-specific archive.
Resource ceilings, installed real-Gemma behavior, host
navigation, rollback, and review remain outstanding. No release is approved.

Once a replacement generation is published, superseded catalogue and Zvec records are reclaimed
in bounded batches.

## Optional advanced packs

Advanced converters, acceleration backends, and rerankers are independent packs rather than
baseline dependencies. Each pack has its own signed manifest, artifact checksum, target triples,
worker-protocol and index-schema range, download/disk/RAM estimate, and baseline comparison. A
server accepts only capability families on its administrator allow-list. Installation verifies the
signature, compatibility, policy, and payload before activation; activation retains one rollback
version per capability family. Removing one family does not alter the others.

Advanced converters receive bounded bytes and trusted metadata, never paths, credentials, provider
handles, or network authority. Deterministic Docling is the built-in PDF-specific advanced-first
converter; other formats remain baseline-first. A promoted format-specific pack may explicitly
select advanced-first conversion; successful advanced output
then carries its own converter fingerprint, while pack absence, incompatibility, or recoverable
runtime failure falls back to the baseline. Cancellation, resource-limit, and encryption outcomes
are not hidden by fallback. Advanced output must preserve the task-0180 structure, report
provenance precision and omissions, and pass the same source, expansion, output, timeout, and
cancellation limits.

The Docling PDF integration is pinned and audited in
[`docling-pdf-evaluation.md`](docling-pdf-evaluation.md). Its deterministic text-layer Adapter is
pure Rust and is the default PDF path. The optional ML mode requires a Procyon-signed managed pack containing PDFium, ONNX Runtime,
layout/OCR/TableFormer models and tokenizers; release builds set `ORT_SKIP_DOWNLOAD=1` and point
Docling only at checksum-verified installed assets. Activating a converter pack returns its signed
affected formats and migration impact. The host must obtain consent for the disclosed
download/disk/RAM cost, rebuild affected PDFs into a candidate generation, and retain the previous
pack and active index until the candidate is complete. Removal or rollback restores baseline PDF
conversion without changing library enrolment.

Acceleration starts in CPU mode. Before sharing an existing index, the accelerated backend must
match CPU vectors within the configured tolerance. A different embedding space is exposed as an
explicit baseline/candidate fingerprint migration and requires building and activating a separate
index generation. Driver or runtime failure returns CPU vectors; it never publishes partial or
unlabelled accelerated vectors.

Reranking is local, quality-gated, bounded to the configured candidate count and text size, and
cancellable. Diagnostics report only model fingerprint, count, input characters, and elapsed time.
Without an active reranker, dense retrieval remains unchanged. `Semantic` remains dense-only;
`Hybrid` is a separately selected mode that combines independently ranked dense and lexical
results using deterministic weighted reciprocal-rank fusion. Fusion uses ranks rather than
incomparable raw scores, applies structured filters first, and rejects a request if any candidate
has a different tenant or library scope.

Every signed advanced-pack report contains comparable baseline and candidate measurements for
multilingual, OCR, exact-term, code, structured-document, duplicate, latency, memory, and storage
fixtures. Rerankers additionally require at least a 0.02 absolute nDCG improvement. Release
packaging tests verify all declared macOS, Windows, and Linux target triples and reject undeclared
targets; platform hardware smoke tests remain mandatory before publishing an accelerated pack.

## Troubleshooting and deletion

To rule out the GPU path, set `PROCYON_GEMMA_FORCE_CPU=1` in the environment of the desktop app (or
`pnpm dev:tauri*`) before a Gemma worker starts. Procyon then launches the worker with
`--gemma-force-cpu`, and Settings reports "Last worker launch: CPU (forced by
PROCYON_GEMMA_FORCE_CPU)". A worker that is already running keeps its backend until it exits. For
promotion checks, use the
[Gemma qualification checklist](qualification/gemma-non-experimental-checklist.md) and its
measurement scripts.

1. Check component/model compatibility and available disk reserve.
2. Inspect root coverage for pending, stale, excluded, skipped, failed, and unavailable counts.
3. Restart the worker; authenticated clients reconnect and incomplete staging generations remain
   invisible.
4. If the derived index is corrupt, preserve authoritative settings, remove only the identified
   derived data directory, and rebuild.
5. For exclusion, monitor every deletion category until complete. Shared vectors remain only while
   another authorized occurrence references them.
6. For complete removal, delete saved conversations/pins, vocabulary attachments and annotations,
   semantic catalog/extracted data, Zvec data, models/runtimes, then verify the deletion inventory.

Manual release verification covers keyboard and screen-reader operation for installation consent,
the enrolment tree, progress/errors, semantic results/evidence, summaries, Ask/citations, profile
setup, and SKOS review in both browser and desktop hosts. Platform packaging smoke tests run with
the optional subsystem installed and absent.
