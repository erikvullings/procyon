# Task index

Derived from `file-manager-coding-agent-spec.md`. One file per task; every task cites the spec
sections it implements. Tasks are grouped below by functional area for readability — this
grouping carries no ordering weight. What determines pick order is each task's own `Depends on`
header: **pick the lowest-numbered `open` task whose `Depends on` tasks are all `done`.** Check
`TASKS/NNNN-*.md`'s own `Status:` line for ground truth; the checkboxes here are a convenience
index and can lag a live edit by one pass.

```bash
# Terminal 1
cargo watch -x "run -p fm-server"
# Terminal 2
pnpm run dev:http
```

Historically this index was organized by the spec's implementation sequence (§33, "Step 1"
through "Step 10") and by milestone (§16). That ordering is no longer reflected here — the project
has shipped past the original milestone boundaries and grouping by function is more useful for
finding related work. If you need the original sequencing rationale, see git history for this
file before the 2026-08-18 reorganization.

## Foundations & core architecture

Repository bootstrap, the domain model, transport layer (REST/SSE/Tauri), the VFS provider
contract, the event bus, and the workspace service. Everything else depends on this layer.

- [x] 0001 Cargo workspace skeleton and crate stubs
- [x] 0002 Frontend Vite + Mithril + TypeScript skeleton
- [x] 0003 Root development scripts, formatting and linting
- [x] 0004 CI skeleton
- [x] 0005 Architecture documentation and initial ADRs
- [x] 0074 README, development commands and roadmap
- [x] 0006 Core domain model in fm-domain
- [x] 0007 Transport DTOs and OpenAPI schemas
- [x] 0008 Axum server with runtime capabilities, OpenAPI JSON and Swagger UI
- [x] 0009 Deterministic OpenAPI export command
- [x] 0010 Orval-generated Fetch client and api:check
- [x] 0011 FileManagerClient interface and runtime selection
- [x] 0012 HTTP FileManagerClient adapter
- [x] 0013 Mock FileManagerClient adapter and fixtures
- [x] 0014 Typed backend event model and event-stream abstraction
- [x] 0015 Tauri 2 shell application and Tauri client adapter
- [x] 0016 VFS provider trait, capabilities and errors
- [x] 0017 Location parsing and path normalization
- [x] 0018 Local filesystem provider: listing, paging and metadata
- [x] 0019 Directory service, snapshots and request cancellation
- [x] 0020 Filesystem watching and directory deltas *(needs 0031)*
- [x] 0031 Rust event bus
- [x] 0032 SSE endpoint
- [x] 0033 Frontend SSE stream, reconnection and connection status
- [x] 0034 Tauri channel event delivery and transport parity
- [x] 0078 Workspace domain model refinement (§5.3)
- [x] 0079 Workspace repository, validation and default-workspace lifecycle
- [x] 0080 Workspace semantic commands, revisions and REST/Tauri surface
- [x] 0081 Workspace events over the shared event bus *(needs 0031)*
- [x] 0082 Frontend WorkspaceProjection, state slice and command dispatch

## Browsing & navigation

The dual-pane shell: layout, panes, tabs, sorting, selection, and finding things.

- [x] 0021 Frontend application state model
- [x] 0022 CSS variable themes: light, dark and follow-system
- [x] 0024 Virtualized directory table component
- [x] 0025 Pane component: tab strip, breadcrumb path bar and status bar
- [x] 0026 Two-pane workspace layout and pane focus
- [x] 0027 Directory navigation, parent navigation and history
- [x] 0028 Selection model and keyboard navigation
- [x] 0029 Sorting and file metadata summary
- [x] 0067 Quick filter
- [x] 0068 Recursive filesystem search
- [x] 0162 Smart folders and saved searches *(needs 0030, 0068, 0089)*
- [x] 0166 Native indexed search *(needs 0058, 0068, 0089)*
- [x] 0223 Workspace chrome and splitter polish *(needs 0025, 0026, 0045, 0094, 0222)*
- [x] 0169 Saved advanced filter presets *(needs 0030, 0067)*
- [x] 0069 Tabs per pane
- [x] 0070 Favourites, bookmarks and recent locations
- [x] 0089 Content search across files
- [x] 0090 Total Commander-style selection toggles (invert, select/deselect by mask)
- [x] 0144 Volumes in Favourites/Go menu, plus Go menu Servers/Cloud/Network sections
- [x] 0139 Directory tree dialog / sidebar tree view *(split out of 0129)*
- [x] 0156 Slow directory navigation (several seconds per folder change) in alpha 5 *(three bugs:
  O(n^2) directory-listing round trips, per-entry async overhead, and the dominant one — watch
  registration blocking the response — see task notes)*
- [x] 0253 Guided walkthroughs and in-app help
- [x] 0259 Directory refresh amplification (large dirs, post-operation) *(needs 0156; real cause of slow delete was a 19 MB operation-history.json — see task notes)*
- [x] 0254 Branch (flat) view *(needs 0019, 0024)*
- [x] 0255 Synchronized browsing *(needs 0027, 0026)*
- [x] 0270 Per-folder view memory *(needs 0029, 0134)*

## Semantic search, RAG & knowledge

Optional local semantic indexing, document summaries, grounded question answering, and curated
SKOS concepts. The architecture epic is complete; implementation proceeds through its independently
releasable dependency chain, with ordinary file-manager behaviour remaining fully functional when
semantic components are not installed.

- [x] 0176 Semantic intelligence architecture epic *(implementation redirected to 0177–0189)*
- [x] 0177 Semantic worker and versioned IPC contract *(needs 0176)*
- [x] 0178 Managed semantic components and model packs *(needs 0058, 0177; production catalog/model
  activation remains measurement-gated by 0188)*
- [x] 0179 Semantic library enrolment and consent policy *(needs 0020, 0030, 0177)*
- [x] 0180 Rust document conversion and structural chunking *(needs 0171–0173, 0179)*
- [x] 0181 Local embedding runtime and Zvec storage *(needs 0177, 0180; production model and
  FLAT/HNSW threshold remain measurement-gated by 0188; upstream v0.7.0 has no macOS x64 artifact)*
- [x] 0182 Incremental semantic ingestion and reconciliation *(needs 0179–0181)*
- [x] 0183 Semantic search and virtual-folder integration *(needs 0162, 0166, 0182)*
- [x] 0184 OpenAI-compatible LLM connection profiles *(needs 0030, 0103)*
- [x] 0185 Representative document summaries *(needs 0182, 0184; production worker/model activation
  remains measurement-gated by 0188)*
- [x] 0186 Grounded RAG Ask experience *(needs 0183, 0184)*
- [x] 0187 SKOS vocabularies and concept virtual folders *(needs 0162, 0182)*
- [x] 0188 Semantic subsystem hardening and evaluation *(needs 0183, 0185–0187)*
- [x] 0189 Advanced converters, acceleration and reranking *(needs 0188)*
- [x] 0190 Local semantic developer bundle *(needs 0178, 0181–0183; explicitly
  non-production and signed only by the public development key)*
- [x] 0191 Real multilingual model in the semantic developer bundle *(needs 0178, 0181, 0190;
  the quality profile installs a pinned, checksum-verified `multilingual-e5-small` pack while the
  compact profiles keep the zero-download fixture; installed-profile switches stage the signed
  target before activation, preserve the device library and folder consent, and automatically
  reindex enrolled roots; the toolbar and command palette expose one context-aware Ask/include
  action, and local roots retain stable filesystem identity)*
- [x] 0192 Deterministic Docling.rs PDF conversion *(needs 0189; pure-Rust Docling-first extraction
  with one-time reindex migration and baseline fallback)*
- [x] 0193 Optional OCRmyPDF fallback *(needs 0192; explicit opt-in, never a mandatory dependency)*
- [x] 0194 Production semantic component catalog *(needs 0178, 0188, 0191, 0192; began after the
  semantic implementation branch was merged and green on main)*
- [x] 0195 Cross-platform semantic release artifacts *(needs 0194; macOS x86-64 explicitly
  unsupported because Zvec 0.7.0 has no matching runtime)*
- [x] 0196 Release desktop semantic activation
- [x] 0197 Production OCRmyPDF discovery and consent *(needs 0193, 0196; optional and does not block
  the first semantic release)*
- [ ] 0198 Semantic release qualification *(experimental-alpha GO; signed semantic-v2 components
  and catalog-enabled installers published; installed v0.3.1 initially missed its existing index
  until restart, so public-installer smoke and digest evidence remain open; stable gate is 0225)*
- [x] 0199 Benchmark bounded multi-query RAG retrieval *(needs 0183, 0186, 0188; records a
  measurable go/no-go without gating the 0194–0198 release chain)*
- [x] 0200 Opt-in multi-query grounded Ask *(needs 0199 and its go decision; single-query remains
  the default and fallback; developer UI removed after the restored handoff showed this experiment
  was not the requested alternative)*
- [x] 0218 Zvec native-runtime qualification preparation *(needs 0195; immutable upstream
  runtime inputs and non-published qualification evidence for blocked task 0198)*
- [x] 0219 Semantic installed lifecycle and privacy qualification *(private four-target installed
  lifecycle, package launch, failure-mode, and privacy matrix passed; manual accessibility remains
  part of blocked task 0198)*
- [x] 0220 Exact-production semantic evaluation *(needs 0188, 0195, 0196, 0218; four-target private
  measurements complete with an honest NO-GO; release publication remains disabled)*
- [x] 0221 Case-fold semantic embeddings *(needs 0181, 0203; versioned Unicode case folding
  for document/query embeddings with a mandatory clean index rebuild)*
- [ ] 0225 Semantic production qualification follow-up *(needs 0198; Windows/Linux native manual
  accessibility, semantic-to-semantic upgrade/rollback, and full stable-release evidence)*
- [x] 0227 Multiformat summary visual evidence *(needs 0180, 0184, 0185, 0192)*
- [x] 0239 Optional EmbeddingGemma 2 semantic package *(needs 0195, 0196;
  v0.6.0 is opt-in and risk-accepted; five-gate qualification remains unclaimed)*
- [x] 0241 Restore Include folder in semantic search *(consent copy simplified; native manual preflight remains open)*
- [x] 0242 Curated SKOS starter vocabularies *(needs 0187; opt-in, independent of release gates)*
- [x] 0243 Generation profile UX and model limits *(needs 0184; independent follow-up)*
- [x] 0244 Bounded large-PDF text and Gemma page vision *(cancelled — remaining installed
  qualification waived for v0.6.0 risk-accepted release; no resource Pass claimed)*
- [ ] 0245 PDF footnote reading order and separation *(needs 0180, 0192; tracked follow-up,
  not an experimental release gate)*
- [x] 0246 Shift Gemma qualification failures left *(cancelled — release owner waived the
  additional qualification rehearsal for v0.6.0; existing gates remain unqualified)*
- [x] 0247 Change Gemma library media consent *(needs 0239; manual release qualification is
  tracked separately and was waived for risk-accepted v0.6.0)*
- [ ] 0248 Gemma non-experimental qualification tooling *(needs 0244; risk-acceptance tooling is
  implemented; exact candidate-bound owner record remains pending; qualification results unchanged)*
- [x] 0250 Read-only fm-server attachment to the desktop semantic library *(needs 0248; feature
  implementation complete; manual citation qualification waived for risk-accepted v0.6.0)*

## Structured knowledge search

Search-first, offline-capable retrieval from intentionally indexed roots. These tasks implement the
restored Structured Knowledge Query specification; LLM parsing and answer generation are optional
layers and never prerequisites for retrieval.

- [x] 0201 Structured knowledge architecture and Zvec audit
- [x] 0202 Native Zvec full-text index and migration *(needs 0201)*
- [x] 0203 Hybrid knowledge retrieval and evidence *(needs 0202)*
- [x] 0204 Knowledge request model and deterministic planner *(needs 0203)*
- [x] 0205 Knowledge DSL and rule-based parser *(needs 0204)*
- [x] 0206 Search-only knowledge UX and host parity *(needs 0205)*
- [x] 0207 Optional answer generation from evidence *(needs 0206)*
- [x] 0208 Knowledge retrieval evaluation and release gate *(needs 0207; measured NO-GO keeps
  production visibility disabled pending production and supported-platform qualification)*
- [x] 0209 Knowledge search pane UX *(needs 0206)*
- [x] 0210 Knowledge search document results *(needs 0209)*
- [x] 0211 Knowledge search result navigation *(needs 0210)*
- [x] 0212 Knowledge search toolbar and PDF sections *(needs 0211)*
- [x] 0213 EPUB semantic indexing *(needs 0180, 0212)*
- [x] 0214 Knowledge toolbar and preview polish *(needs 0212)*
- [x] 0215 Knowledge results scroll and position fixes *(needs 0214)*
- [x] 0216 Knowledge retrieval relevance *(needs 0215)*
- [x] 0217 Base alpha release 0.1.0-24 *(excludes semantic and Ask modes)*
- [x] 0228 Unified Knowledge Ask pane *(needs 0186, 0207, 0209)*
- [x] 0235 Search then Ask in one Knowledge tab *(needs 0207, 0228; separate question, full-width
  answer, decoded JSON, selectable prose)*
- [x] 0236 Keep the semantic worker warm while semantic search is enabled *(needs 0235)*
- [x] 0237 Tolerate per-file failures during semantic reconciliation *(OneDrive timeouts)*
- [x] 0238 Basket as a virtual folder *(needs 0165; regular pane columns, folder groups,
  keyboard selection and F-keys)*

## File operations

Copy, move, rename, delete, and everything that mutates the filesystem — plus the operation
engine, conflict handling, clipboard, drag-and-drop, comparison and checksums that back it.

- [x] 0035 Operation engine core: jobs, scheduler, progress
- [x] 0036 Operations API and operation centre UI
- [x] 0037 Operation: create directory
- [x] 0038 Operation: rename
- [x] 0039 Operation: copy a single file
- [x] 0040 Operation: copy a directory tree
- [x] 0041 Operation: move files and directories
- [x] 0042 Operation: duplicate
- [x] 0043 Operation: move to Trash / Recycle Bin
- [x] 0044 Operation: permanent delete with confirmation
- [x] 0045 Conflict detection, policies and resolution dialog
- [x] 0046 Operation cancellation, pause and resume
- [x] 0047 Operation queue and history
- [x] 0240 Background activity and quit safety *(needs 0036, 0047, 0182)*
- [x] 0048 In-application clipboard copy / cut / paste
- [ ] 0062 Drag and drop within the app and with the OS *(in_progress — Finder drag-in/out works,
  but drag-out shows a false no-operation cursor; Explorer manual checks remain)*
- [x] 0075 Directory comparison and synchronization
- [x] 0077 Checksums and duplicate-file detection
- [x] 0093 Copy filename and path actions
- [x] 0160 Safe operation undo
- [x] 0161 Saved synchronization profiles *(needs 0030, 0075)*
- [x] 0163 Durable transfer recovery *(umbrella; needs 0035, 0047, 0108; split into 0299–0303, 0315–0317)*
- [x] 0165 File collection basket *(needs 0035, 0048, 0108)*
- [x] 0168 Create symbolic links and Windows shortcuts *(needs 0035, 0058)*
- [x] 0222 File operation dialog clarity *(needs 0044, 0045, 0112)*
- [x] 0256 Compare by content and file diff *(needs 0075, 0099)*
- [x] 0257 Split and combine files *(needs 0035, 0077)*
- [x] 0258 Permissions and ownership (chmod/chown) editor *(needs 0140, 0035, 0058)*
- [x] 0268 Folder snapshots and diffs *(needs 0077, 0075)*
- [x] 0272 Disk-space guard before transfers *(needs 0096, 0035)*

## Actions, shortcuts & command palette

The action registry that everything (menus, palette, keybindings, plugin contributions) is built
on, plus Total Commander shortcut-parity work.

- [x] 0049 Backend action registry
- [x] 0050 Configurable keybinding dispatcher
- [x] 0051 Command palette
- [x] 0052 Context menus and context-sensitive action availability
- [x] 0167 Declarative automation recipes *(needs 0035, 0049, 0051)*
- [x] 0128 Total Commander shortcut parity — quick wins
- [ ] 0129 Total Commander shortcut parity — features requiring new subsystems *(scoping task;
  triage each row into its own task, decline, or merge)*

## Viewing, editing & preview

Looking at and editing file contents without leaving the app.

- [x] 0071 Preview service and initial preview panel *(archive-summary/plugin-preview
  extensibility split out to 0141/0142)*
- [x] 0072 Multi-rename tool
- [x] 0076 Archive provider: browse, mutate and passwords
- [x] 0086 F4 edit-in-external-editor action
- [x] 0087 F3 view action
- [x] 0088 Lister-style instant large-file viewer with lazy search
- [x] 0099 In-app text file editor with Markdown preview *(after 0088)*
- [x] 0100 Read-only streaming structured-data viewer
- [x] 0140 File/folder Properties dialog *(split out of 0129)*
- [x] 0141 Archive summary preview *(split out of 0071)*
- [x] 0142 Plugin-contributed preview renderers *(split out of 0071; bundled torrent/eml/vcard-ical previews on by default)*
- [x] 0149 Saved Multi-Rename presets *(needs 0072; quick win layered on the existing rule engine)*
- [x] 0150 Video playback in the F3 Lister viewer *(needs 0088; native `<video>`, mirrors the
  existing `<audio>` path — see the task for the large-file caveat)*
- [ ] 0158 Safe large structured-file editing *(needs 0100; safety gate, copy-only if approved)*
- [x] 0159 Structured viewer Tauri UX regressions *(needs 0100)*
- [x] 0171 DOCX preview in the F3 viewer *(needs 0088)*
- [x] 0172 Bounded spreadsheet preview *(needs 0100)*
- [x] 0251 SQLite database preview *(needs 0100, 0142; builtin with search, filters and read-only SQL)*
- [x] 0252 Open the F3 viewer in a separate window *(needs 0088; setting `viewerInSeparateWindow`)*
- [x] 0173 PPTX content preview *(needs 0088)*
- [x] 0174 macOS Quick Look action *(needs 0059, 0088)*
- [x] 0260 Seekable media streaming for the viewer *(needs 0088, 0150)*
- [x] 0261 Playlist files (M3U, M3U8, PLS, XSPF) as a track list *(needs 0088, 0142)*
- [x] 0262 Audio queue and persistent mini-player *(needs 0260, 0261)*
- [x] 0263 Play a folder or selection as a queue *(needs 0262)*
- [x] 0264 Export selection or basket as a playlist *(needs 0165, 0261)*
- [x] 0269 Archive-aware playback and preview *(needs 0076, 0260)*
- [x] 0271 Editor actions on a path or URL under the cursor *(needs 0099)*
- [x] 0277 View GeoJSON on a map *(needs 0275, 0088)*
- [x] 0278 Simple GeoJSON editor (geojson.io-style) *(needs 0277, 0099)*
- [x] 0279 View GPX tracks, routes and waypoints on a map *(needs 0275, 0088)*
- [x] 0280 View KML and KMZ on a map *(needs 0275, 0088, 0076)*
- [x] 0281 Convert and export between GeoJSON, GPX, KML/KMZ and CSV *(needs 0277, 0279, 0280)*
- [x] 0282 Minify GeoJSON, GPX and KML files *(needs 0281)*

## Metadata, icons & views

How entries are represented: icons, thumbnails, grid view, git status, extended attributes, and
disk-usage visualization.

- [x] 0085 Directory entry icons (themeable, with optional native-icon overlay)
- [x] 0091 Native file icon overlay (backend-served, layered over 0085) *(after 0085; needs 0059)*
- [x] 0094 Tabler icon subset for the workspace toolbar
- [x] 0096 Mounted volume capacity
- [x] 0097 Directory aggregate totals (size/file count) independent of pagination
- [x] 0130 Windows native file icon extraction *(split out of 0060; layers onto the 0091 overlay
  pipeline)*
- [x] 0134 Thumbnails for images/video and a grid/icon view mode
- [x] 0135 Git status column/badges
- [x] 0136 Extended attributes, Finder tags and Spotlight comments editor
- [x] 0118 Integrate parallel-disk-usage with WinDirStat Treemap View
- [x] 0230 Disk usage: stop at volume and cloud-only boundaries *(ideas from BlitzTree)*
- [x] 0231 Disk usage: canvas cushion treemap with zoom and richer colours
- [x] 0232 Disk usage: clean-up candidates *(needs 0231)*
- [x] 0233 Disk usage: flat-array tree transport *(needs 0230–0232)*
- [x] 0234 Disk usage: macOS getattrlistbulk scanner *(needs 0230)*
- [ ] 0170 Perceptual image duplicate detection *(needs 0077, 0134)*
- [x] 0145 Surface Finder tags/Spotlight comment editing in the Properties dialog *(split out of
  0136; 0140 landed mid-task, after 0136's own standalone dialogs were already built — done: the
  Properties dialog gained capability-gated Tags/Comment sections for a single entry, reusing a
  shared `FinderTagsEditor`; the standalone context-menu dialogs are kept)*
- [x] 0151 Fix Windows git-status/history: `canonicalize()` vs. `git2` path mismatch *(needs 0135;
  uses `dunce::canonicalize()` to keep filesystem and libgit2 paths comparable on Windows)*
- [x] 0265 Duplicate and near-duplicate music finder *(needs 0077)*
- [ ] 0266 Broken-link doctor *(needs 0068, 0168)*
- [x] 0267 Tag and EXIF fields in multi-rename *(needs 0072, 0149)*
- [x] 0273 Full image metadata viewer (EXIF, IPTC, XMP) *(needs 0088)*
- [x] 0274 Edit image metadata (EXIF, IPTC, XMP) *(needs 0273, 0035)*
- [x] 0275 Map component with a replaceable tile source *(needs 0030)*
- [x] 0276 Show images on a map (folder or selection) *(needs 0273, 0275, 0134)*
- [x] 0372 Named colour themes on the token registry *(after 0022; Claude Code, Solarized, Dracula, Nord, Gruvbox)*
- [x] 0373 Plugin icon fills keep contrast on every surface *(after 0092, 0372)*

## Plugins & extensibility

The Lua plugin runtime, sample plugins, and icon-theme plugins.

- [x] 0053 Plugin API, manifest, discovery and permissions
- [x] 0054 Plugin runtime with error isolation
- [x] 0055 Sample plugin: Copy Markdown Path
- [x] 0056 Sample plugin: File Age column
- [x] 0057 Plugin management UI
- [x] 0092 Catppuccin icon theme *(after 0085)*
- [x] 0095 Distributable icon theme plugins *(after 0053, 0085, 0092)*
- [x] 0226 Sandboxed JavaScript and SPA plugins *(needs 0053, 0054, 0057; closed with Linux smoke and macOS shortcut check unverified - see task notes)*

## Remote & cloud connections

Everything that reaches a filesystem that isn't the local disk: SSH/SFTP, FTP/FTPS, OS-mediated
cloud and network locations, and the connection framework underneath them.

- [x] 0101 OS cloud-backed locations
- [x] 0164 Cloud file availability controls *(needs 0058, 0101, 0134)*
- [x] 0102 Mounted network volumes
- [x] 0103 Remote connection framework
- [x] 0104 SFTP provider
- [x] 0105 SSH terminal actions *(extended the embedded terminal drawer to run on the remote host
  over SSH)*
- [x] 0106 FTP and FTPS provider
- [x] 0109 Remote change tracking *(needs 0104, 0106)*
- [ ] 0107 External remote desktop launch
- [x] 0108 Cross-provider transfer planning *(needs 0104, 0106)*
- [x] 0110 Native OneDrive provider *(personal and Microsoft Entra work accounts;
  needs 0103, 0108, 0109)*
- [ ] 0138 OS-level "Mount share…" action *(needs 0102; low priority — only if OS-native mounting
  causes friction)*
- [x] 0146 S3-compatible object storage provider *(needs 0103, 0108, 0109 — unlike 0110/0111, no
  OS mount covers this)*
- [x] 0147 WebDAV provider *(implementation + isolated real-protocol fixture coverage complete;
  verified end-to-end against a real Apache `mod_dav` server via the gated
  `tests/real_server.rs` — Basic auth field-proven, Digest proven against the fixture)*

**Parked (freezer)** — not declined outright, just not planned near-term; revisit only if a
concrete need surfaces:

- [ ] 0111 Native SMB provider *(frozen 2026-08-14 — same reasoning: 0102's OS-mediated mounted
  shares already cover the common case; optional, needs 0103, 0108, 0109)*

## Desktop & platform integration

Native OS hooks (Finder/Explorer, Trash, menu bar, terminal), packaging, and desktop-only
behavior.

- [x] 0058 Platform adapter traits and capability reporting
- [x] 0059 macOS platform integration *(Finder alias resolution is explicitly reported unsupported
  through the runtime capability contract)*
- [ ] 0060 Windows platform integration *(in_progress — core integration is complete; explicit
  `.lnk` opening and real UNC-share verification remain)*
- [x] 0061 Open with default application, reveal in file manager, open terminal
- [ ] 0063 Desktop packaging, signing and notarization *(in_progress — signed/notarized macOS DMG
  is published and Homebrew-launch verified; Windows signing remains unconfigured)*
- [x] 0229 Desktop self-update and Windows icon *(needs 0015, 0030, 0063)*
- [ ] 0175 Mac App Store distribution *(needs 0063; separate sandboxed variant)*
- [x] 0126 Embedded terminal drawer
- [x] 0132 Windows defect: operation routes return 500 / deadlock *(pre-existing, found while
  verifying 0060; blocked the Windows pre-commit hook)*
- [ ] 0133 Populate native menu bar content (macOS + Windows) *(in_progress — macOS manually
  verified; manual Windows visual verification remains)*
- [x] 0127 External terminal application choice *(pick a specific app, e.g. ghostty/Warp, from the
  context menu)*
- [ ] 0131 Windows native menu bar *(in_progress — HWND hook point and HMENU attachment are
  implemented; manual Windows verification remains)*
- [ ] 0137 Services menu (macOS) / "Send to" (Windows) integration *(in_progress — implementation
  and automated coverage complete; manual macOS and Windows invocation checks remain)*
- [x] 0148 Application deleter (macOS) *(needs 0059, 0061; macOS-only — Windows/Linux already have
  their own uninstall conventions)*
- [ ] 0249 OS file clipboard in the desktop app *(needs 0048, 0058; in_progress — macOS manual
  round-trip verified; Windows and Linux compile-checked only, manual round-trips remain)*

## Settings & workspace management

Persisted app configuration and multi-workspace/window state.

- [x] 0030 Settings service
- [x] 0083 Settings editor UI *(after 0050 and 0057)*
- [x] 0084 Workspace management UI *(after 0069; 0082 already complete)*
- [x] 0143 Workspace last-active restore and per-window desktop placement *(wired up unused
  `WorkspaceService::start`; multi-window support; per-workspace window-frame restore via
  tauri-plugin-window-state; macOS Space placement explicitly out of scope, no public API)*
- [ ] 0157 Workspace/folders not restored on relaunch, and TCC access re-prompts (alpha 5)
  *(in_progress — fixed the "Dock icon does nothing with zero windows" bug (missing
  `RunEvent::Reopen` handler) and stabilized the app identifier/binary name; full TCC persistence
  still needs real Apple Developer ID signing, out of scope here — see task notes)*

## Quality, security & accessibility

Cross-cutting non-feature work: hardening, performance, a11y, diagnostics, i18n, and the
dev-only inspector.

- [x] 0023 Development-only mithril-inspector integration
- [x] 0064 Browser/server mode security hardening (§22)
- [x] 0065 Performance fixtures and benchmarks (§28)
- [x] 0073 Diagnostics view and structured logging (§30)
- [x] 0224 Frontend diagnostics and native reload *(needs 0015, 0073, 0133)*
- [x] 0098 Frontend i18n with translate.js
- [ ] 0066 Accessibility review (§29) *(in_progress — automated axe-core phase complete; manual
  keyboard/screen-reader passes still outstanding)*

## Architecture deepening (internal, non-user-facing)

Refactors to increase module depth, testability, and AI-navigability. No behavior change.

**Frontend** — 0112–0117 complete, but `app-shell.ts` has since regrown to ~3,298 lines (from the
~1,816-line post-0112–0117 low) as new features were bolted onto the same closure. 0153 gave it a
typed controller-composition seam (`app/controller-registry.ts`'s `buildControllers`) that
constructs, wires, and tears down every shell-lifetime controller through one declarative spec
instead of 12 hand-wired `let` + `create*Controller(...)` + scattered teardown call sites — a new
controller now needs one registry entry, not new bespoke wiring code. That seam did *not* shrink
`app-shell.ts`'s line/import count (it went up slightly, ~3,264 → ~3,298): each `*ControllerContext`
object literal still has to live in `app-shell.ts` itself, since it closes over the shell's own
`let`-declared local state — moving it elsewhere isn't possible without either duplicating that
state into a shared object first (a materially larger, separate refactor) or renaming ~126
existing controller-usage call sites throughout the file to route through the registry, which was
judged too large/risky a mechanical sweep for this pass. See 0153's Agent Notes for the full
reasoning; a future pass could revisit the line-count criterion via one of those two routes. 0154
and 0155 (found in the same 2026-08-25 pass) are additional frontend/backend deepening candidates,
not part of the original AppShell decomposition.

- [x] 0112 Extract Operations Controller from AppShell
- [x] 0113 Extract EventHandler Registry from AppShell
- [x] 0114 Decompose Pane Component *(1,324 lines → sub-modules)*
- [x] 0115 Migrate AppShell Closure State to Meiosis Store *(gradual, slice-by-slice)*
- [x] 0116 Centralize Selections-to-Locations Translation
- [x] 0117 Deepen Connections Model with Full Lifecycle
- [x] 0153 Give AppShell a controller composition seam instead of hand-wiring *(composition seam
  built via `buildControllers`; line/import count did not drop, criterion revised — see note above
  and Agent Notes)*
- [x] 0154 Replace global keydown if/else chain with an ordered dispatch table *(54 named routes
  with a directly testable dispatch seam)*

**Backend** — `FileManagerService` (~5,800 lines originally) was decomposed through 0119–0123.
The production facade is now ~1,336 lines of constructor wiring and capability delegation.
Operations, action invocation, search/comparison, checksums, file editing, connections, plugins,
content streaming, and mapping concerns live in dedicated modules with interface-level tests.

- [x] 0120 Extract Operation Planner module *(needs 0119)*
- [x] 0121 Extract File Editor Service *(needs 0119)*
- [x] 0122 Extract Connection Facade *(needs 0119)*
- [x] 0123 Extract Plugin Manager module *(needs 0119)*
- [x] 0124 Narrow Location URI parsing in fm-domain *(structural parsing is provider-neutral;
  registered providers own scheme routing and URI admission)*
- [x] 0125 Make Search Engine VFS-provider agnostic *(independent)*
- [x] 0119 Decompose FileManagerService into capability sub-services
- [x] 0152 Give Scheduler::run_job an atomic interruption-state seam *(fm-operations; found and
  fixed a real conflict-resolution deadlock bug along the way — see task notes)*
- [x] 0155 Add unit-level coverage for S3 provider multipart upload paths *(private upload-client
  seam; bounded transient retries and partial-failure aborts covered without the fixture server)*
- [x] 0283 Semantic indexing for large JSONL files *(streamed converter; whole-line windows fed to the
  worker as sub-documents with absolute line/byte provenance, no file-size limit; skipped-line counts
  are in the host report/log only, not the UI, see task notes)*
- [x] 0284 Corpus themes and 2D embedding cluster map *(done — themes, map, folder selection, SKOS labels;
  document-granular theme search by decision, see task notes; needs 0185, 0283)*
- [ ] 0285 Rebuild PDF table rows in semantic conversion *(open — text-layer path emits one paragraph per
  table cell; related to 0284)*
- [x] 0286 OCR: opt-in replace original PDF with OCR'd version *(done — local writable files only,
  verified replace, original to trash; builds on 0197; real OCRmyPDF + OS trash not run end-to-end)*
- [x] 0287 Chunk size range 256-1000 estimated tokens *(done — 400/512 defaults kept; `for_model_input_limit`
  left unwired)*

**Incremental deepening epic (0288)** — six deepening candidates found by the
`improve-codebase-architecture` skill. 0288 is the parent: tick it only when all five subtasks
close. Every subtask is `Depends on: none`, so they are independently pickable in any order —
use `Priority` to sequence: 0289–0291 are `high`, 0292–0293 are `medium`. 0289, 0290 and 0291
are frontend; 0292 and 0293 are backend. 0290 and 0293 both target files that earlier tasks
in this section already shrank once (0153's controller seam, 0119–0123's capability decomposition)
and have since regrown — read 0153's and 0119's Agent Notes before starting, they record why the
previous pass stopped where it did.

- [ ] 0288 Incremental architecture deepening *(parent — tracks 0289–0293, no code of its own)*
- [x] 0289 Decompose FileManagerClient god interface *(frontend, high — 1,195-line interface /
  100+ methods; 4–6 sub-clusters assembled in `createClient.ts`; mock adapter 6,504 → −30%)*
- [x] 0290 Extract feature wiring from app-shell.ts *(frontend, high — 7,978 → < 4,800 lines;
  per-capability `*-wiring.ts` modules; proposed order: operations, workspace, navigation, settings)*
- [x] 0291 Split knowledge-search-dialog.ts monolith *(frontend, high — 3,234 → < 500 lines into
  search controller / evidence renderer / answer generator / citation resolver / scope classifier; done to ~1,700 lines, pane state/controller split left open)*
- [x] 0292 Fold Rust pass-through mapping modules into owning crates *(backend, medium — 8 of 15
  folded; remaining 7 are 160–990 lines, so the "< 50 lines" criterion is not met)*
- [x] 0293 Replace the FileManagerService constructor chain with ServiceConfig *(backend, medium —
  `ServiceConfig` + `from_config`; capability injectors and public-method count deliberately left)*
- [x] 0295 Document-graph layout experiment *(eval, low — graph ≈ current path on prose; typographic
  gates help paragraph recall; not ported)*
- [ ] 0296 Typography for the geometric PDF path: headings, citation markers, footnotes *(backend,
  medium — implemented; retrieval A/B negative at 512 tokens, open decision)*
- [x] 0297 Semantic settings redesign: global folders, workspace multi-select, per-file details
  *(done — frontend + backend; per-file size override replaced by a global limit, see Agent Notes)*
- [x] 0298 Corpus themes: folder scope selector and export (Markdown, Word, SKOS) *(backend +
  frontend, medium — scope clusters to chosen folders; global remembered choice; export model + 3 renderers)*
- [x] 0299 Durable transfer journal *(parent 0163; needs 0035, 0047; commits group-flushed every 250 ms, see Agent Notes)*
- [x] 0300 Transfer recovery classification on restart *(parent 0163; needs 0299; no resumable verdict until 0303)*
- [x] 0301 Bounded retry with exponential backoff for transfers *(parent 0163; needs 0035; copies/duplicates only)*
- [x] 0302 Optional post-transfer verification *(parent 0163; needs 0035, 0047; copies only, streaming read-back)*
- [x] 0303 Provider byte-range and multipart resume *(parent 0163; needs 0299, 0300, 0301; shared machinery + SFTP; S3 and WebDAV split into 0315/0316)*
- [x] 0315 S3 multipart upload resume *(parent 0163; needs 0303; seal + UploadPartCopy)*
- [x] 0316 WebDAV transfer resume *(parent 0163; needs 0303; ranged reads only, uploads restart)*
- [x] 0317 FTP upload completion and resume *(parent 0163; needs 0303; APPE)*
- [x] 0318 F3 viewer: HTML preview and raw-source toggle *(frontend, low)*

## 2026-12 review: fm-application and fm-agent

From the 2026-12-05 code review. Three parents (0374, 0383, 0390) track no code of their own; tick
each only when its subtasks close. Most subtasks are independently pickable — use `Priority`. 0381
(unified agent session) unblocks 0386, 0399 and simplifies 0384; 0391 (permission policy) gates the
harness features that change things.

**fm-application deepening** — no behaviour change.

- [x] 0374 fm-application deepening after the 2026-12 review *(parent — tracks 0375–0382)*
- [x] 0375 Move logic and state out of the FileManagerService facade *(backend, high — RAG/summary/view logic and state into their coordinators)*
- [x] 0376 Split FileManagerService::from_config into per-area builders *(backend, medium — 451-line constructor; builds on 0293)*
- [x] 0377 Split llm_profiles; extract transport and thinking into fm-llm *(backend, llm, high)*
- [x] 0378 Extract the knowledge, semantic and RAG cluster into fm-knowledge *(backend, semantic, medium; needs 0375, 0377)*
- [x] 0379 Move evaluation modules out of the production build *(backend, eval, low)*
- [x] 0380 Split operation_planner into submodules *(backend, operations, medium)*
- [x] 0381 Unify chat and terminal agent sessions in agent_host *(backend, agent, high)*
- [x] 0382 Group fm-application modules into folders *(backend, low; needs 0378)*

**fm-agent extensibility**

- [x] 0383 fm-agent extensibility: easy tools and plugins *(parent — tracks 0384–0389)*
- [x] 0384 Let tools own their capabilities instead of a fixed ToolContext *(backend, agent, high)*
- [x] 0385 Dynamic tool names and descriptions without interning *(backend, agent, medium)*
- [x] 0386 Declarative tool packs instead of registry string patching *(backend, agent, medium; needs 0381)*
- [x] 0387 Lua plugins contribute agent tools through ToolSource *(backend, agent, plugins, medium; needs 0385)*
- [x] 0388 ModelProfile: ship measured profiles or remove the stub *(backend, agent, low)*
- [x] 0389 Language-neutral continue nudge *(backend, agent, low)*

**Self-contained agent harness** — ordered by impact.

- [x] 0390 Self-contained agent harness (Claude Code / OpenCode parity) *(parent — tracks 0391–0400)*
- [x] 0391 Agent permission policy engine and modes *(backend, agent, frontend, high)*
- [x] 0392 Agent runs shell commands itself in a sandbox *(backend, agent, high; needs 0391)*
- [x] 0393 General file writes, multi-edit and glob for the agent *(backend, agent, medium; needs 0391)*
- [x] 0394 Agent lifecycle hooks *(backend, agent, plugins, medium; needs 0391)*
- [x] 0395 Sub-agents with isolated context *(backend, agent, medium; needs 0386)*
- [x] 0396 Plan mode and todo tool for long agent tasks *(backend, agent, frontend, medium; needs 0391)*
- [x] 0397 Agent checkpoints, rewind and session resume *(backend, agent, frontend, medium)*
- [x] 0398 Token usage and cost accounting for agent turns *(backend, agent, llm, frontend, medium)*
- [x] 0399 Headless agent mode in fm-cli *(backend, agent, cli, low; needs 0381)*
- [x] 0400 Custom agents and slash commands from Markdown *(backend, agent, frontend, low)*
- [x] 0401 Conversation ledger *(backend, agent, medium — per-conversation board, checkpoints, token count and tool limit in one injected `ConversationLedger` instead of five global maps; needs 0396-0400)*
- [x] 0402 Shared compaction decision *(backend, agent, low — `compact_history`/`CompactionOutcome` and the progress and failure texts in fm-agent; chat and terminal keep only storage mapping; needs 0353, 0398)*
- [x] 0403 ChatGenerator seam out of chat.rs *(backend, agent, low — the model-call trait and its LlmProfileService impl move to `agent/chat_generator.rs`; pure relocation)*
- [x] 0404 Tool capability-injection rule *(backend, agent, low — ADR 0013: new capabilities go in `Extensions`; typed `ToolContext` slots only for what the loop or policy reads; guard test lists the closed set; needs 0384)*

## Proposed features (new backlog)

Freshly proposed user-facing features, not yet picked up. Numbers 0306+ avoid the transfer-recovery
subtask block (0299–0303) and the earlier corpus-themes follow-ups.

- [x] 0306 Find similar files (semantic neighbors) *(frontend + backend, medium — "find files like
  this one" over the existing embedding index; the highest-leverage way to surface the semantic
  investment)*
- [ ] 0307 Watched-folder auto-organizer *(backend + frontend, high — standing rules that act on new
  file arrivals; composes VFS watching + operation engine, designed as a subset of future 0167 recipes)*
- [x] 0308 Disk-cleanup report *(frontend + backend, medium — actionable by-type/largest/oldest/junk
  lists over already-loaded entries, reusing disk-usage totals)*
- [x] 0309 Quick hash panel *(frontend + backend, low — instant SHA-256/MD5/etc. for a selection via
  the existing checksum capability)*
- [x] 0310 Fuzzy quick-filter (and type-to-select) *(frontend, medium — fzf-style subsequence matching
  shared by the quick filter and keyboard type-to-select; opt-in recursive scope; done — see Agent Notes)*
- [x] 0311 Gallery lightbox *(frontend, low — full-screen flip-through over the grid + F3 viewer; needs 0134)*
- [x] 0312 New-file-from-template *(frontend + backend, low — context-menu "New ▸" templates, built-in
  + plugin-contributed, over the create-file operation)*
- [ ] 0313 More compelling timeline / date view *(frontend, medium — enhance 0134's photo-mode day
  grouping into a real, virtualized timeline: day/week/month/year granularity, a chosen date axis
  incl. EXIF date-taken, and a calendar-strip minimap; additive, day stays the default)*
- [x] 0314 Global quick-filter match-mode toggle *(frontend — fuzzy vs contains switch driving both
  the filter and type-to-select; done, global in-memory, commit 0c11dd11)*
- [x] 0319 Compact window toolbar *(frontend + settings — overflow menu, `compactToolbar` setting, sync-browsing on/off icons)*
- [x] 0320 Archives inside archives *(backend + frontend — browse/read nested archives, zero-copy for stored ZIPs, edit one level deep with a save/discard prompt)*
- [x] 0321 LLM-assisted file creation *(backend + frontend, low — "Assistant" in the editor opens a chat tab in the other pane that drafts file contents via the configured LLM profile, streamed; "Draft with assistant" in the template picker; nothing hits disk without save; done)*
- [x] 0322 LLM endpoints and roles in Settings, consent at configuration *(backend, frontend, settings, medium — endpoints, roles (chat, embeddings), consent in the endpoint editor, a top-level LLM (AI) section; done. Embeddings consumer and reindex moved to 0328; needs 0184, 0243)*
- [x] 0323 First-run LLM endpoint detection *(backend, frontend, settings — loopback probes, first-run setup, and repeatable detection in Settings)*
- [x] 0324 Chat tab in a pane *(backend, frontend, medium — general chat as a tab beside the editor, like the assistant; saved conversations per workspace; read-only context: folder listing, selection, one file's contents; done, browser pane not yet checked visually)*
- [x] 0325 Image generation pane *(backend, frontend, low — chat-shaped pane: crumb bar of earlier generations, preview above, full-width prompt below, five single-choice controls in the status row (style, finish, size, quality, steps) plus a starting picture taken from the other pane's cursor; the image model is bound separately from chat and named "Image generation"; nothing written before Save; OpenAI-style and Model Studio task APIs; browser host walked in the mock build, Tauri host and a live generation not; needs 0322)*
- [ ] 0326 Natural-language search *(backend, frontend, medium — describe a search in a sentence, reviewed as an editable structured query; needs 0322, 0324, 0368)*
- [ ] 0327 Voice push-to-talk commands *(backend, frontend, desktop, low — local speech-to-text mapped to a whitelist of intents; file-changing intents always confirmed; needs 0324)*
- [ ] 0328 Embeddings role consumer *(backend, semantic, settings, low — semantic indexing uses the embeddings role; cloud only with the allow-cloud flag and consent; reindex on model change; needs 0322)*
- [x] 0329 Paste images into the chat *(backend, frontend, low — image paste for vision-capable chat endpoints; needs 0324, 0325; verified in the mock browser build)*
- [x] 0330 Cross-platform color tags with tag virtual folders *(backend, frontend, medium — Procyon-owned tag store that works on every OS, unlike Finder tags (0136); tags open as virtual folders grouping files across directories, reusing smart-folder plumbing (0162); done, not verified in the Tauri app)*
- [x] 0331 Git branch switch and pull/push in the status bar *(backend, frontend, medium — branch, ahead/behind, switch, and pull/push as cancellable operation jobs; extends the status bar (0025) and git status (0135); done, not verified in the Tauri app or against a real remote)*
- [x] 0332 Customizable toolbar and sidebar *(frontend, settings, medium — add, remove, reorder and label-toggle any registered action; sidebar items editable; default layout unchanged; needs 0049, 0094, 0319)*
- [x] 0333 Local LLM assistance in the terminal pane *(frontend, backend, settings, medium — Warp-style NL-to-command, explain/fix output, blocks via OSC 133; uses the 0322 LLM endpoints only; needs 0126, 0322; phases 1–2 confirmed, agent mode out of scope; phase 1 and 2 implemented, uncommitted; fish unverified)*
- [x] 0334 Re-qualify the Zvec 0.8.1 runtime for semantic releases *(backend, semantic, release, high)*
- [x] 0335 Smoother semantic and desktop release flow *(release — automatic worker qualification, candidate refresh and preflight, with opt-in Gemma in the standard desktop release)*
- [x] 0336 Terminal assistant: session, full context and agent loop *(backend, frontend, settings, medium — per-tab session, OS/cwd/listing/blocks/selection context shown as chips, always-on explain/fix, small Rust tool loop with approved `run_command`; reopens 0333's agent-mode scope; implemented with JSON-in-text tools; verified manually in the Tauri app with `docs/testing/terminal-assistant-manual.md` (most steps; not every shell/endpoint combination); needs 0126, 0322, 0324, 0333)*
- [x] 0337 Notes: terminal sessions to runbooks *(backend, frontend, settings, semantic, medium — `NotesService`; plain Markdown notes folder (suggested default, overridable at setup), "Save session as note" with redaction and review, semantic enrolment via the normal disclosure as a second setup step, `search_notes` semantic with in-process text fallback, `read_note`/approved updates as assistant tools; thin, Obsidian-compatible, not a PKM; done, not verified in the Tauri app or with a live LLM; needs 0336)*
- [x] 0338 Terminal assistant: create files with a batch approval *(backend, frontend, settings, medium — create-only `write_file` for `.md`/`.txt` in one approved output folder; sandboxed like `read_file`, never overwrites, redacted, capped; one approval per batch or session; needs 0336, 0337)*
- [x] 0339 Shared agent harness: tool registry, skills, notes as skills *(backend, frontend, settings, medium — one `AgentTool` registry and loop for the terminal assistant and the chat (createTool-style: one type per tool, prompt/native tool list generated); native tool calling with text-protocol fallback; Agent Skills catalogue with `read_skill`; notes as in-app virtual skills; chat gains read-only file/notes/skills tools with server-root checks; needs 0324, 0336, 0337, 0338)*
- [x] 0340 fm-agent review and hardening *(backend, medium — reusable layer-0 harness without DTOs (host interrupts and errors), derived schemas, single strict parse, concurrent read-only calls, `TurnOptions`, skill header cache, sandbox before document conversion, chat keeps the question, server deny tests; done; needs 0339)*
- [x] 0341 Native tool messages in the agent harness *(backend, medium — structured assistant/tool messages with call ids for OpenAI-compatible and Ollama, group-aware conversation fit, text fallback; needs 0340)*
- [x] 0342 Skills and instruction files through the location's provider *(backend, medium — `SkillStore` over the VFS so SSH working folders show remote skills; AGENTS.md/CLAUDE.md in both agents' prompts; needs 0341)*
- [x] 0343 Terminal assistant: session root, @ files, / skills and commands *(frontend, backend, medium — recursive cached @ completion under the session root incl. new files; / completion for skills and note skills; /new, /clear, /compact, /model; needs 0342)*
- [x] 0344 Terminal assistant: chat input and drawer layout *(frontend, high — `#` opens a chat input so questions never touch the shell line; header row for folder/Ask/help/close; block actions as a hover dot; queued follow-ups; needs 0343)*
- [x] 0345 Agent tool: summarize_file in a fresh context *(backend, high — documents summarised in a model call of their own (`SideModel`), parts combined, only the summary enters the conversation; follow-ups: duplicate check, summary cache, dropping used results, `delegate`; needs 0344)*
- [x] 0346 Music folder view with CD-case album thumbnails *(backend, frontend, medium — folder cover art (cover.jpg or embedded tag picture) as folder thumbnail, jewel-case frame style per tab; needs 0134)*
- [x] 0347 Picture metadata under thumbnails and in hover tooltips *(backend, frontend, settings, medium — configurable caption lines in the grid, EXIF tooltip with larger preview; shares caption fields with 0346; needs 0134, 0273)*
- [x] 0348 No default answer-token caps *(backend, frontend, settings, high — no `max_tokens` unless the profile sets one, old 1024 default migrated away, cut-off prose kept, raw-stream bound no longer mistaken for a reply limit; needs 0345)*
- [x] 0349 html5ever readable HTML conversion and worker dependency refresh *(backend, semantic, high — html5ever + dom_smoothie main-content extraction, baseline/11; semver-compatible closure updates and rusqlite 0.43 in the same Gemma re-qualification; docling upgrade split out)*
- [x] 0350 Summaries of long documents *(backend, high — budget named in conversion errors, size-scaled deadline for agent reads, summaries combined in rounds instead of a 12-part cap; needs 0345)*
- [x] 0351 Agent harness: close the main gaps with Pi *(backend, agent — parent of 0352–0355; sub-agents, plan mode and a general hook system out of scope)*
- [x] 0352 Agent edit_file tool with approval *(backend, agent, frontend — exact-string replace, diff approved by the person, fingerprint check; part of 0351)*
- [x] 0353 Agent conversation compaction by summary *(backend, agent — older exchanges summarised incrementally instead of dropped; part of 0351)*
- [x] 0354 Saved, resumable and forkable agent sessions *(backend, agent, frontend — terminal sessions persisted, chat keeps tool history, fork from here; needs 0353; part of 0351)*
- [x] 0355 Steering a running agent turn *(backend, agent, frontend — messages typed during a turn delivered between tool rounds; part of 0351)*
- [x] 0356 Assistant auto-approve mode *(frontend, agent, high — per-session `/auto`: commands, writes and edits run without asking unless very dangerous; part of 0351)*
- [x] 0357 Document hub virtual folder with per-extension subfolders *(backend, frontend, settings, medium — one-click "Documents" virtual folder over a configurable base path (default ~) and extension list, with a virtual subfolder per extension; extends 0162, shares plumbing with 0330)*
- [x] 0358 Assistant session memory through the semantic index *(backend, agent, semantic — session summaries as Markdown records in the notes folder, indexed under its consent, found with `search_notes`; needs 0353, 0354)*
- [x] 0359 Chat conversations: tool history, compaction and forks *(backend, agent, frontend — schema 2 with agent messages, chat compaction, fork from here, delete saved terminal sessions; split from 0353/0354)*
- [x] 0360 Agent harness robustness across models *(backend, agent — argument aliases, JSON repair for native calls, tiered edit matching, guiding errors, loop control, measured model profiles, eval suite)*
- [x] 0361 Thinking effort: role default, per-conversation choice *(backend, frontend, llm — `auto`/off/low/medium/high mapped per endpoint with fallback; Settings default, chat header picker, terminal `/effort`)*
- [x] 0362 Learn a model's thinking controls from its served chat template *(backend, llm, frontend — minijinja analysis of oMLX templates, learned list per endpoint and model, origin in Settings; needs 0361)*
- [x] 0363 Read-only web_fetch tool for the assistants *(backend, agent — no prompt per fetch: step lines, one setting, no private addresses, exfiltration guard; browsing stays with skills)*
- [x] 0364 Command approvals that explain what the command does *(frontend, backend, agent — model's explanation plus Procyon's own effects summary of shell lines and scripts; read-only scripts run without asking)*
- [x] 0365 "Look things up" toggle, and local pages the person names *(frontend, backend, agent — tooltip; local hosts read only when named in the person's own words, metadata never; needs 0363)*
- [x] 0366 Recorded model exchanges for offline agent tests *(backend, agent, medium — cassette recorder and replay through `ScriptedModel`/`ReplayHost`, secret-refusing, opt-in via the eval runner; needs 0360)*
- [x] 0367 Tool footprints and structured file results *(backend, agent, frontend, medium — reads/writes footprints so disjoint calls run together; `FileChange` as host-only metadata for diffs; needs 0340, 0352)*
- [x] 0371 In-loop file approvals, shared by chat and terminal *(backend, agent, frontend, medium — edit_file/write_file run in the turn behind one approval event and `decide_approval`; the chat can change files like the terminal; needs 0367)*
- [x] 0368 Structured final answers from agent turns *(backend, agent, medium — output schema with reprompts and no unvalidated answers; 0326 adopts it; needs 0341)*
- [x] 0369 Full JSON Schema validation of tool arguments *(backend, agent, low — validate after alias and repair, before the tool runs; needs 0360)*
- [x] 0370 Refreshable tool sources for the agent, including MCP *(backend, agent, settings, medium — generation tokens and liveness; MCP client with per-server trust and approval; needs 0339)*

### Review follow-ups (2026-12-14, tasks 0405–0407)

From the second architecture review of the agent cluster. Its other candidates are done (3, as
0403; 1 mostly, as 0402) or deferred (4, an image-generation crate: 3.8k lines of transport, but
nothing is churning there yet).

- [x] 0405 Absorb the turn shell into `AgentSession::run` *(backend, agent, medium — one event mapper and neutral turn result instead of two ~150-line host shells; a third host, the CLI, inherits it; needs 0381, 0401)*
- [x] 0406 Compaction: one "summarised N messages" wording and count *(backend, agent, low — what 0402 left; needs 0402)*
- [x] 0407 Local-server discovery through the probe transport seam *(backend, llm, low — `detect()` stops building its own reqwest client, so it is testable with the existing fake)*

### Architecture review follow-ups (2026-12-06, tasks 0412–0421)

From the third architecture review (backend, frontend and fm-agent separately, with benchmarking
against Pi and OpenCode in mind). Agent track first: it makes the harness measurable.

- [x] 0412 Typed tool-call outcome and a neutral trajectory *(backend, agent, medium — `CallOutcome`/`TurnEvent::Call` beside the step line, `trajectory` module with JSONL and ATIF v1.8 export (not run through Harbor's validator); eval classifies by outcome; needs 0398, 0405)*
- [x] 0413 HeadlessAgent capability in fm-application *(backend, agent, cli, medium — `run_headless_agent` over the shared session: ephemeral endpoint, limits, auto-approve, trajectory; `fm-cli agent` is flag parsing and no longer rewrites saved settings; needs 0399, 0412)*
- [x] 0414 Record and replay a whole agent session at the model-call seam *(backend, agent, cli, medium — recording/replaying `ChatGenerator`, cassette v2, side calls included; `fm-cli agent --record/--replay`; needs 0366, 0413)*
- [x] 0415 One background-scan job registry *(backend, medium — `JobRegistry` with bounded retention (16 finished jobs) and one page clamp shared by link doctor, music duplicates and snapshots)*
- [x] 0416 Viewer-session kernel and structured-source readers *(backend, medium — `ViewerSessions<S>` and `CancelGuard` shared by DOCX, PPTX, structured and SQLite viewers; per-format readers behind `StructuredSource`; one session cap)*
- [x] 0417 Semantic indexing policy and RAG cancellation move out of the Tauri adapter *(backend, server, desktop, medium — `SemanticIndexingPolicy` in fm-application; new `rescanSemanticRoot` route; on the server rescan is a no-op until managed semantic runs there, and the frontend does not call it yet)*
- [x] 0418 Close the client seam: window host and terminal behind FileManagerClient *(frontend, high — `WindowHostClient`, `TerminalClient`; no `@tauri-apps` import outside the adapters)*
- [x] 0419 One call path per client adapter *(frontend, high — `compose-clients`, `http-call` (`expectStatus`), abortable Tauri invoke; mock adapter 1,756 → 197 lines; needs 0418)*
- [x] 0420 Move the shell's UI state into the store *(frontend, high — overlays, capabilities, requests, environment, panels, ui and workspace slices; controllers read one `state()` snapshot; per-tab directory caches stay local by design; needs 0290)*
- [x] 0421 Split AppShell: directory view model, window host, dialog host *(frontend, medium — app-shell.ts 6,248 → 4,739 lines; backend-event, window activity, workspace sync and terminal bridge extracted with direct tests; needs 0418, 0420)*

### Self-improving agent harness (tasks 0408–0411, 0423)

Cheap improvement loops instead of reflect-rerun-compare on every session. Deterministic signals
come first (0408, 0409); LLM reflection runs only at error-then-recovery moments (0410); offline
A/B evaluation (0411) gates learned changes when live scoring is not enough. 0409 and 0411 are
independent of 0408.

- [x] 0408 Agent tool friction statistics *(backend, agent, cli, medium — content-free per-call signals from the loop, aggregated per tool and model; `fm-cli agent stats`)*
- [x] 0409 Propose permission rules from repeated approvals *(backend, agent, frontend, settings, medium — "approve and always allow `git status*`" after N approvals; never widens rules by itself)*
- [x] 0410 Lessons store: learn from recoveries, scored by outcome *(backend, agent, frontend, semantic, medium — one-line lessons as notes, opt-in, budgeted injection, retired when they don't help; needs 0408)*
- [x] 0411 Offline A/B evaluation with replayed tool results *(backend, agent, low — live model against a recorded world; "keep if not worse" for prompts, descriptions, skills, lessons; needs 0366)*
- [x] 0429 One command classifier, in fm-agent *(backend, agent, frontend, medium — port dangerous-command/command-effects to Rust; backend alone decides proposals and read-only runs; UI renders effects from the DTO; needs 0364, 0409)*
- [x] 0423 Tool dialects: present tools in the names a model was trained on *(backend, agent, settings, low — per-profile renames of the same tools, probed from unknown names in friction stats, adopted only when 0411 says not worse; needs 0408, 0411)*

### Cloud photo annotation (tasks 0422–0428)

- [ ] 0422 Annotate cloud photos without downloading originals *(backend, frontend, semantic, remote, medium — Graph thumbnails in memory, image embeddings, face clusters named by the person, vision-LLM captions; local index first, opt-in XMP sidecar write-back; parent of 0424–0428; needs 0110, 0273, 0274)*
- [x] 0424 Provider-level reduced images and OneDrive thumbnails *(backend, remote, medium — `read_preview` + `NATIVE_PREVIEW`, Graph thumbnails in memory, fallback via fm-metadata; needs 0110, 0134)*
- [x] 0425 Photo annotation job, XMP import and image embeddings *(backend, frontend, semantic, remote, medium — incremental scan on the job registry, existing XMP sidecars seed the index, text-to-image search; needs 0424, 0415, 0273)*
- [x] 0426 Photo captions with the vision LLM *(backend, semantic, medium — only photos still missing a description, favourites then newest; needs 0424, 0425)*
- [ ] 0427 Faces, clusters and the people UI *(backend, frontend, semantic, medium — XMP-named regions seed labels, naming never automatic; needs 0424, 0425)*
- [x] 0428 Opt-in write-back of annotations (XMP sidecar first) *(backend, frontend, remote, low — merges into existing sidecars, never bulk; needs 0426, 0427, 0274)*
- [ ] 0430 EmbeddingGemma 2 on the GPU on Windows and Linux *(semantic, release, low — opt-in backend like `gemma-metal`, CPU fallback, same tolerances; needs 0425)*
- [x] 0431 Find photos by where they came from (camera, screenshot, WhatsApp) *(backend, frontend, semantic, medium — metadata rules first, optional Gemma zero-shot; filter and bulk delete to the recycle bin; needs 0425)*
- [x] 0432 Sidecars and index entries follow their photo *(backend, frontend, remote, medium — companions in delete/move/rename/copy jobs, index re-key on rename, orphaned-sidecar cleanup on confirmation; needs 0425)*
- [x] 0433 Photo tags and caption reuse from embeddings *(backend, frontend, semantic, medium — zero-shot tags from photo vectors, near-duplicate caption reuse before 0426's model calls; measured thresholds; needs 0425, 0426)*
## 2026-12 competitor review: Sumatra File Manager, Arke, rustyfiles

Gaps found by comparing with three file managers (2026-12-09). Numbers 0440–0459 reserved for
this block.

- [ ] 0440 Published performance benchmarks against Finder and Explorer *(cross-cutting, high — end-to-end numbers for big folders, memory, trash, copy and search; fix the worst gap; needs 0065)* *(in progress: harness landed; Finder/Explorer comparison open)*
- [ ] 0441 Own whole-disk name index *(backend, high — NTFS MFT + USN journal, bulk walk + FSEvents; covers what Spotlight and Windows Search skip; needs 0166)*
- [x] 0564 Use the name index in the app *(backend, high — second part of 0441)*
- [ ] 0565 Windows name index from the NTFS MFT, as an optional service *(backend, medium — needs 0564)*
- [ ] 0442 Default file manager and "Show in folder" takeover *(desktop, medium — opt-in Win+E, folder handler, reveal requests, single instance, a restore path; needs 0060)*
- [ ] 0443 Copy engine: small-file parallelism, speed cap, keep awake, Dock/taskbar progress *(backend, medium — needs 0303)*
- [x] 0444 Background work never downloads cloud placeholders *(backend, high — `is_online_only` on the provider; thumbnails and semantic indexing skip iCloud/OneDrive placeholders)*
- [ ] 0445 Cloud placeholder badge, download action and remaining background readers *(cross-cutting, medium — needs 0444)*
- [ ] 0446 Offline network shares fail fast and show the last known listing *(backend, medium — needs 0102)*
- [ ] 0447 Read-only control API for launchers and scripts *(desktop, low — state/open/run/search over a local channel; never changes files; needs 0442)*
- [x] 0448 Split and multi-volume archives *(backend, medium — `.7z.001`, `.zip` + `.z01`, `.part1.rar`; needs 0076)*
- [ ] 0449 Command-palette prefix modes *(frontend, low — `>` `@` `#` `$` `?` `:` `!` `,`; `=` is 0570's; needs 0051)*
- [x] 0450 Justified Photos view *(frontend, low — rows at each picture's aspect ratio, virtualised; needs 0134; done except the cloud-placeholder icon, blocked on 0445)*
- [ ] 0451 "What Procyon won't do" and privacy page *(docs, low — every network connection, derived from the code)*
- [ ] 0452 Ports in use, with the owning process and a stop action *(cross-cutting, medium — needs 0058)*
- [ ] 0453 Local-network transfer between Procyon instances *(cross-cutting, medium — pairing code, encrypted, resumable; implemented, awaits a person's security review and a two-machine test)* *(implemented; security review and two-machine test open)*
- [ ] 0454 Cloud-only OneDrive files through the OneDrive API, unmetered networks only *(backend, medium — reduced copies instead of downloads; shared metered-network gate for all background cloud jobs; needs 0444, 0424, 0425)*

## 2026-12 JSONL feeds and vocabulary-driven themes

- [x] 0455 Single-file JSONL enrolment with a chosen field mapping *(backend, frontend, semantic, medium — needs 0283)*
- [x] 0456 Cluster the corpus by a user-supplied SKOS vocabulary *(backend, frontend, semantic, medium — needs 0284, 0187, 0455)*
- [x] 0457 Keep JSONL fields for display without indexing them *(backend, frontend, semantic, medium — needs 0455)*
- [x] 0458 Skip unchanged documents on the semantic startup scan *(backend, frontend, semantic, medium — needs 0455)*
- [x] 0459 Embed only the title and body of JSONL records *(semantic, medium — needs 0455)*
- [x] 0460 Label indexed text with the concepts of a SKOS vocabulary *(backend, semantic, high — needs 0456, 0459; 0456 assumed a labelling phase that did not exist)*
- [x] 0461 Do not block the main thread on the first semantic status read *(desktop, medium)*
- [x] 0462 Concept map and readable theme passages *(semantic/frontend, medium)*

## Working on tasks 0463–0542

These tasks have four extra sections for step-by-step work:

- **Start here**: the files to read first. Paths are exact; a path that doesn't exist yet is a file
  the steps create.
- **Steps**: do them in order. "Phase A/B" or "one PR each" means separate pull requests; finish and
  verify one before starting the next. A step that says "record in Agent Notes" means write the
  finding or decision into the task file before continuing.
- **Verify**: run every command listed before calling the task done. Test name filters
  (`cargo nextest run -p crate word`) assume new tests contain that word; name new tests so they do.
  If a DTO changed, also run `pnpm api:export && pnpm api:generate && pnpm api:check`.
- **Out of scope / Decisions**: don't do what is listed as out of scope; follow the decisions instead
  of reopening them.

If a step's first check contradicts the task's Context (for example, a bug turns out not to exist),
stop, write what you found in Agent Notes, and don't change code for that step.

## Model guidance for 0463–0542

Most of these tasks are written so a smaller model can implement them step by step. The tasks below
are not: they are security-critical, can lose data, or need protocol-level precision. A smaller
model may draft them, but a stronger model (or a person) reviews the diff before merge; where the
table says "human review", a person also signs off in the task's Agent Notes before release. Each of
these tasks repeats this in its own **Model guidance** section.

| Task | Recommended | Reason |
|---|---|---|
| 0463 | stronger model | changes the `TurnHost` contract for every host and the cassette format; subtle ordering bugs between native calls, results and reasoning replay. |
| 0473 | stronger model | refactor across four hosts with no behaviour change allowed; easy to break event ordering or persistence silently. |
| 0476 | stronger model + human review | OS sandbox profiles are security boundaries; a too-wide rule silently removes protection. |
| 0491 | stronger model + human review | data-loss path: per-item source removal, journaling and crash recovery must agree exactly. |
| 0504 | stronger model | SFTP request pipelining at protocol level; ordering, back-pressure and error handling are subtle. |
| 0506 | stronger model + human review | builds shell commands from file names; quoting mistakes are command injection. |
| 0521 | stronger model + human review | authentication: token format, constant-time checks, pairing and revocation are security-critical. |
| 0522 | stronger model + human review | credential storage and encryption at rest; key handling mistakes expose every saved password. |
| 0524 | stronger model | rename graph ordering, cycle breaking and rollback must be correct on every filesystem. |
| 0527 | stronger model + human review | new upload/download endpoints on a network-facing server; path handling and limits are security-critical. |
| 0535 | stronger model + human review | implements Cryptomator crypto; must match the spec byte for byte and needs a recorded security review. |
| 0539 | stronger model + human review | opens a listener on the local network; token scoping and path restriction are security-critical. |

## Implementation order for 0463–0542

Work in waves (waves 1 to 3 are finished apart from the leftovers below). Within a wave, follow the numbered order; tasks in different **tracks** can run in
parallel (the agent and semantic tracks touch different crates from the file-manager waves). Never
start a task before everything in its `Depends on` line is `done`; the order below already respects
those lines and the ordering notes inside the tasks' Steps. Tasks marked † need a stronger model or
human review (see Model guidance above).

**Open prerequisites from earlier tasks:** 0411 (needed by 0469, 0474), 0167 (by 0533), 0453 (by
0539), and the in-progress 0062 (by 0528) and 0066 (by 0530).

### Left over from waves 1 and 2

Both waves are otherwise finished. None of this blocks wave 3.

- 0493 The pipeline is 0.9–1.1× the old loop at 30 ms against the fixtures, not 3× (the providers
  now pipeline themselves); under `tc netem`, S3 upload at 100 ms is slower than the old loop.
- 0496 "Open with…", USB eject, icons and the Trash view are written but never run on Linux; first CI run
  of the Linux desktop test.
- 0514 Provider hashes in hash mode; per-provider case sensitivity.
- 0523 Content search over SSH still streams files instead of running `grep`.
- 0524 Name rules of SMB and exFAT destinations.

### Track B — JSONL and SKOS analysis (parallel with waves 2–7)
1. 0487 Split the largest modules, starting with `fm-semantic-worker` (enabler: fewer conflicts for
   the tasks below; the other files can follow later).
2. 0489 Typed theme IPC with streamed responses (removes the 1 MiB limits that 0478, 0481 and 0483
   run into).
3. 0477 Typed record facets.
4. 0478 Better concept matching.
5. 0480 Analyst feedback and precision.
6. 0479 Stance verification (needs 0478).
7. 0485 Background, incremental labelling.
8. 0482 Message-level results with explanations (needs 0478).
9. 0481 Timeline, sources, reach, co-occurrence (needs 0477).
10. 0484 Case file and reproducible export (needs 0477, 0480).
11. 0483 Standard SKOS import and larger vocabularies.
12. 0486 Discovered themes suggest concepts.

### Wave 3 — Remote providers and archives (finished apart from these)
- 0509 Google Drive and Dropbox: the providers are written and tested, not connected to the app
  (sign-in needs a Google OAuth client id and a Dropbox app key from the owner; registration,
  connection form, server copy, change feed).
- 0534 Manual checks: Time Machine with a real backup drive; File History written by Windows.
- 0505 The SSH agent offering certificates; jump host chains link only the nearest hop.
- 0506 Extracting and packing archives on the server, and pausing: blocked, reasons in the task.
- 0541 Manual check of discovery on real network hardware.

### Wave 4 — Viewing, editing, compare and UI
1. 0511 Themes: palettes, live updates, custom themes. **Done.**
2. 0515 Terminal behaviour (needs 0511). **Done.**
3. 0512 Editor essentials. **Done.**
4. 0513 File compare merge and large files (needs 0511). **Done.**
5. 0501 More thumbnail formats (needs 0500). **Done.**
6. 0502 Viewer renditions for HEIC/TIFF/RAW (needs 0501). **Done.**
7. 0519 Video remux and subtitles. **Done.**
8. 0518 Photo culling. **Done.**
9. 0530 Accessibility announcements and alternatives (needs 0066).
10. 0517 Directory tree scale and live updates. **Done.**
11. 0526 Git actions on files (needs 0513). **Done.**
12. 0528 Drag-and-drop polish (needs 0062).
13. 0531 Notes backlinks and capture (needs 0512).
14. 0520 More preview types.
15. 0532 GIS formats and place search.

### Wave 5 — New features
1. 0540 Shell integration (needs 0496). **Done** (platform checks by hand pending).
2. 0536 Image batch tools. **Done**; see its notes for limits.
3. 0537 PDF tools. Done, including the viewer page strip; desktop not checked by hand.
4. 0533 Automation rules (needs 0167). **Done**; semantic and audio conditions open.
5. 0539† Quick sharing (needs 0453, 0521).
6. 0535† Encrypted vaults (needs 0522). **Done.**
7. 0538 Audio tags. **Done.**
8. 0525 Settings export, backups, portable mode. **Done**; see its notes for portable-mode gaps.

### Anytime
- 0490 Lazy locale bundles: small and independent. **Done.**
- 0487 for the remaining large files: split a file just before a task changes it heavily.

## 2026-12 Review: agent harness, JSONL/SKOS analysis, architecture

From the 2026-12-19 review; the harness comparison with MiniMax Code and gptme is in
`docs/evaluations/fm-agent-harness-comparison-2026-12-19.md`. Numbers 0463–0490.

Agent harness (`fm-agent`, `fm-llm`, `agent_host`):

- [x] 0463 Typed model replies: native tool calls never pass through text *(agent, llm, high — prose `TOOL` lines run on native endpoints today; reasoning replay; dropped calls get results)*
- [x] 0464 Retries, backoff and stream recovery for model calls *(llm, agent, high — `Retry-After`, 429/5xx, broken streams, cut-off replies)*
- [x] 0465 Cache-stable prompt prefix *(agent, llm, high — request-ranked skills in the system prompt; front-dropping inside turns)*
- [x] 0466 Anthropic Messages, OpenAI Responses and Gemini wire protocols *(llm, settings, medium — needs 0463)*
- [x] 0467 Compaction inside a turn instead of dropping tool results *(agent, medium — needs 0465)*
- [x] 0468 Start tools while the reply is still streaming *(agent, medium — needs 0463)*
- [x] 0469 Programmatic tool calling for read-only tools *(agent, low — needs 0411, 0476)* — done and off by default; the A/B on one local model is inside the noise
- [x] 0470 Progressive MCP tool disclosure and protocol version negotiation *(agent, mcp, medium)*
- [x] 0471 Decide "keep going" from structure, not phrases *(agent, low — needs 0463)*
- [x] 0472 Missing agent tools: web search, patch, ask the person, image results *(agent, frontend, medium)*
- [x] 0473 One TurnHost for chat, terminal and headless *(agent, medium)*
- [x] 0474 Measured comparison with MiniMax Code and gptme *(agent, cli, docs, medium — needs 0411)* — done; hosted model skipped
- [x] 0475 fm-agent public API hygiene *(agent, low)*
- [x] 0476 OS sandbox for agent commands *(agent, desktop, medium)* — done; no Landlock (bubblewrap on Linux)
- [x] 0542 Release the agent harness as standalone crates (`sendril-*`) *(agent, docs, medium — needs 0474, 0475, 0476)*
- [ ] 0543 The `sendril` command-line coding agent *(agent, cli, release, medium — needs 0542)* — partial: `run`, `chat`, saved sessions and the sandbox done (0.3.0); TUI open
- [x] 0544 Keep secret files from the commands the agent runs *(agent, cli, high)*
- [x] 0545 `sendril chat`: line editing, history and Ctrl-C *(cli, high)*
- [x] 0546 `sendril chat`: slash commands, custom commands and skills *(cli, medium — needs 0545)*
- [x] 0547 `sendril run`: piped input *(cli, medium)*
- [x] 0548 `sendril`: permission rules in the config file *(cli, medium)*
- [x] 0549 `sendril`: sub-agents on other machines *(agent, cli, medium — needs 0554)*
- [x] 0550 Skill discovery: hint, matching, find_skill, slash-only skills *(agent, cli, medium)*
- [x] 0551 `sendril`: agents from `agents/*.md`, moved from Procyon *(agent, cli, medium)*
- [x] 0552 `sendril`: sub-agent roles, coordinator plans *(agent, cli, medium — needs 0549, 0554)*
- [x] 0553 `sendril`: talk to the coordinator while sub-agents work *(agent, cli, low — needs 0552)*
- [x] 0554 `sendril`: named teams in the config *(agent, cli, medium — needs 0551)*

JSONL feeds and SKOS analysis:

- [x] 0477 JSONL record fields as typed facets *(semantic, high — date, source, reach as filters; needs 0455, 0457)*
- [x] 0478 Better concept matching: several vectors, examples and coded terms *(semantic, high — needs 0460; evaluation waived, unmeasured)*
- [x] 0479 Promotes, reports or refutes: verify concept hits with a model *(semantic, agent, frontend, high — needs 0478)*
- [x] 0480 Analyst feedback, calibration and per-concept precision *(semantic, frontend, high — needs 0460)*
- [x] 0481 Analysis views: timeline, sources, reach and co-occurrence *(frontend, semantic, medium — needs 0477)*
- [x] 0482 Message-level results with "why it matched" *(frontend, semantic, medium — needs 0478)*
- [x] 0483 Import standard SKOS files and lift the vocabulary size limit *(semantic, frontend, medium)*
- [x] 0484 Case file and reproducible export of findings *(frontend, semantic, medium — needs 0477, 0480)*
- [x] 0485 Label in the background, incrementally, with progress *(semantic, frontend, medium — needs 0460)*
- [x] 0486 Discovered themes suggest new concepts *(semantic, frontend, low — needs 0460)*

General architecture:

- [x] 0487 Split the largest backend modules *(backend, semantic, medium — needs 0288)*
- [x] 0488 One command table for HTTP routes and Tauri commands *(backend, desktop, medium)*
- [x] 0489 Typed protobuf messages and streamed responses for theme IPC *(semantic, medium)*
- [x] 0490 Load only the active locale *(frontend, low)*

## 2026-12 Review: file-manager core (operations, archives, media, remote)

From the 2026-12-20 review of copy/move/delete, archives, thumbnails, viewers and remote providers.
Numbers 0491–0510.

Copy, move, delete:

- [x] 0491 A move that falls back to copy-then-delete never deletes what it did not copy *(operations, high — skipped, mismatched or failed children are removed with the source tree today; prove with a test first)*
- [x] 0492 Local copies: progress, pause and cancel inside a file *(operations, platform, high — `tokio::fs::copy` path reports nothing and cannot be cancelled; drop `cp -c`)*
- [ ] 0493 Overlap reading and writing in streamed transfers *(operations, remote, high)*
- [x] 0494 Keep modification times and metadata when copying between providers *(operations, remote, medium)*
- [x] 0495 Cheaper copy verification and server-side hashes *(operations, remote, medium — needs 0493)*
- [ ] 0496 Linux platform adapter: trash, open, reveal, volumes, thumbnails *(desktop, platform, high — Linux has no trash today)* *(in progress: Open with, eject, icons, Trash view landed; GNOME/KDE checks open)*
- [x] 0510 More conflict choices: older, size, rename existing, resume *(operations, frontend, low)*

Archives:

- [x] 0497 More archive formats, and single-file bzip2/xz *(archives, medium — `x.txt.bz2` is misread as tar; zstd, ISO, CAB, deb/rpm, dmg)*
- [x] 0498 Archive creation: encryption, split volumes, formats, progress, any location *(archives, frontend, medium)*
- [x] 0499 Browse remote archives without downloading them *(archives, remote, medium — needs 0493)*

Thumbnails and viewers:

- [x] 0500 Thumbnail cache keyed by identity, with partial reads *(media, high — every hit reads the whole file; nothing above 25 MB gets a thumbnail)*
- [x] 0501 Thumbnails for HEIC, RAW, more video, rendered PDF and Office *(media, platform, medium — needs 0500)*
- [x] 0502 Viewer renditions for images the web view cannot show *(media, frontend, medium — needs 0501)*
- [x] 0503 Text viewer and editor: encodings beyond UTF-8 *(viewers, medium)*

Remote:

- [x] 0504 SFTP throughput: pipelined requests and parallel channels *(remote, high — needs 0493)*
- [x] 0505 SSH: keyboard-interactive, jump hosts, ~/.ssh/config, certificates *(remote, frontend, medium)*
- [x] 0506 Server-side operations over SSH *(remote, operations, medium — needs 0504)*
- [x] 0507 OneDrive: server-side copy, shared files, other drives, links, versions *(remote, frontend, medium)*
- [x] 0508 FTP and WebDAV: exact listings, implicit FTPS, large uploads *(remote, medium — needs 0494)*
- [ ] 0509 Google Drive and Dropbox providers *(remote, frontend, low — needs 0507)*

## 2026-12 Review: themes, editing, compare, terminal, disk usage, photos, previews

From the 2026-12-20 review. Numbers 0511–0520.

- [x] 0511 Custom themes, per-theme syntax and terminal colours, live updates *(frontend, themes, medium — open terminals keep old colours; syntax uses five tokens for every theme)*
- [x] 0512 Editor essentials: brackets, folding, multiple cursors, modern parsers *(frontend, editor, medium — lazy languages, `.editorconfig`, 3 MB limit)*
- [x] 0513 File compare: merge, syntax colours, larger files, images and binary *(frontend, backend, comparison, medium — needs 0511)*
- [ ] 0514 Folder compare: Unicode and case matching, DST shifts, moved files *(backend, comparison, medium — NFD vs NFC names pair as two files today; needs 0495)*
- [x] 0515 Terminal behaviour: line endings, scrollback, search, rendering, links *(frontend, desktop, terminal, medium — `convertEol` on a PTY; 1 000-line scrollback; needs 0511)*
- [x] 0516 Disk usage: remote locations, history, shared extents *(backend, frontend, medium)*
- [x] 0517 Directory tree: large folders, live updates, all roots *(frontend, low)*
- [x] 0518 Photo culling: ratings, flags, side-by-side compare, RAW+JPEG as one *(frontend, backend, photos, medium)*
- [x] 0519 Video playback beyond the web view's codecs, with subtitles *(backend, frontend, media, medium)*
- [ ] 0520 More preview types: fonts, mail, calendar, notebooks, 3D, certificates, executables *(frontend, backend, low)* *(in review: steps 5–7 landed; real-file checks open)*

## 2026-12 Review: security, credentials, search, rename, settings, git

From the 2026-12-20 review. Numbers 0521–0526.

- [x] 0521 fm-server session tokens: HMAC, constant-time check, no tokens in logs *(server, security, high — `==` comparison; `?token=` on every route and logged by `TraceLayer`; tokens never expire)*
- [ ] 0522 Persistent, protected credentials on Linux and in fm-server *(desktop, server, security, high — in-memory today, lost on restart)*
- [x] 0523 Search: ignore rules on request, parallel walk, more archives, remote search *(backend, search, medium — gitignored files are never found today)*
- [x] 0524 Batch rename: chains, swaps, case-only renames, all or nothing *(operations, medium)*
- [x] 0525 Settings export, import, backups and portable mode *(settings, low)*
- [x] 0526 Git actions on files: diff, stage, discard, commit, history *(git, low — needs 0513)*

## 2026-12 Review: browser host transfers, drag and drop, i18n, accessibility, notes, maps

From the 2026-12-20 review. Numbers 0527–0532. Workspace restore is covered by the open 0157.

- [ ] 0527 Browser host: upload from and download to the person's computer *(frontend, server, high — server mode has no upload or download today)*
- [ ] 0528 Drag and drop: spring-loaded folders, auto-scroll, more targets, text and links *(frontend, desktop, low — needs 0062)*
- [x] 0529 Sort names and format numbers and dates in the person's language *(frontend, i18n, medium — collator fixed to `en`)*
- [ ] 0530 Accessibility: operation announcements, visual views, screen-reader pass *(frontend, accessibility, medium — needs 0066)*
- [ ] 0531 Notes: backlinks, daily note, quick capture, pasted images *(notes, low — needs 0512)* *(implemented; desktop image drop and real-desktop checks open)*
- [x] 0532 Maps: GeoPackage, Shapefile, FlatGeobuf, and place search *(geo, low)*

## Vault

- [x] 0555 Vault for logins, authenticator codes and private notes *(backend, frontend, security, medium)*
- [x] 0556 Change the vault's master password *(backend, frontend, security, medium)*
- [x] 0557 Unlock the vault with the macOS Keychain *(backend, frontend, security, medium)*
- [x] 0558 Import secrets into the vault *(backend, frontend, security, medium)*
- [x] 0559 sendril: read an API key from a file *(cli, medium)*

## Comics

- [x] 0560 Extract a library crate from compress_comics *(backend, medium — external repo; Procyon integration is a later task)*
- [x] 0562 Compress comics from the context menu *(backend, frontend, medium — needs 0560)*

## Build and developer tooling

- [x] 0561 Reduce `target/` disk usage during development *(build, medium)*

## Performance

- [x] 0563 Copying many small files takes 6.9 times as long as `cp -R` *(backend, high — from 0440)*

## Everyday utilities

From a design interview on 2027-01-01, in the agreed order.

- [ ] 0566 Separate macOS bundles for Apple Silicon and Intel *(release, medium)*
- [x] 0567 Clipboard editor with text and file transforms *(frontend, backend, medium)*
- [x] 0568 Password generator command *(frontend, medium)*
- [x] 0569 Convert an image to a favicon set *(backend, frontend, media, medium)*
- [x] 0570 Calculator with units in the command palette *(frontend, backend, low)*
- [x] 0571 Notes view: list, editor, preview and backlinks *(frontend, low)*
- [x] 0572 Background exec results report back to the model *(agent, medium)*
- [x] 0573 Turn contract: stop before the model when a required capability is missing *(agent, medium — phase 1 deterministic; phase 2 classification deferred)*

## Web and social media research

From a design discussion on 2027-01-02: topic and overview research, collected in one JSONL format that the
semantic index and the viewer understand. In the suggested order.

- [x] 0574 Research records: one JSONL format, layouts and safe updates *(backend, agent, high; needs 0455)*
- [ ] 0575 Index only the new records of a JSONL file that grew *(backend, semantic, high; needs 0455, 0574)*
- [ ] 0576 F3 shows JSONL one record at a time, research records as messages *(frontend, backend, high; needs 0574)*
- [ ] 0577 YouTube as a research source through yt-dlp *(backend, agent, high; needs 0574)*
- [ ] 0579 Collect research sources into files, and update them later *(backend, agent, cli, high; needs 0574, 0577)*
- [ ] 0578 Telegram public channels as a research source (opt-in) *(backend, agent, medium; needs 0574)*
- [ ] 0580 Websites as a research source: feeds, sitemaps and paging *(backend, agent, medium; needs 0578, 0579)*
- [ ] 0581 Web search without running a server: Brave, and SearXNG setup *(backend, agent, settings, medium; needs 0472)*
- [ ] 0582 Research skill with a topic and an overview mode *(agent, medium; needs 0577, 0579)*
- [ ] 0583 Read pages that load more by scrolling or clicking *(agent, backend, low; needs 0580)*
