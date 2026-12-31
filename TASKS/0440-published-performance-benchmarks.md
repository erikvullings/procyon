# 0440 Published performance benchmarks against Finder and Explorer

Status: in_progress
Priority: high
Subsystem: cross-cutting
Depends on: 0065

## Context
Two Rust/GPUI competitors (Arke, rustyfiles; reviewed 2026-12-09) publish numbers: a
100,000-file folder opens in 0.1–0.7 s with 52–128 MB, 20,000 files go to the Recycle Bin in
0.02–0.2 s, a 4-million-file name index builds in about 10 s. Procyon has criterion benches
(`crates/*/benches`) and fixture generation (`fm-cli fixture`, task 0065), but no end-to-end
numbers a user would recognise, and the webview list is the likely weak spot.

## Acceptance Criteria
- A reproducible harness measures, on the packaged desktop app and on the http host:
  time to first paint and to fully listed for 1k / 10k / 100k-entry folders, resident memory
  after listing 100k entries, sort and filter latency on 100k entries, trash of 20,000 small
  files, copy of 10,000 small files and of one 4 GB file, name search across a large tree.
- The same scenarios run against Finder (macOS) and File Explorer (Windows) where they can be
  driven, or are timed by hand with the method written down.
- Results, hardware and method live in `docs/benchmarks.md`; the README links them.
- The worst gap found gets its own follow-up task with a target number.
- A CI job keeps the reduced set from regressing (extends 0065's thresholds).

## Implementation Notes
- Frontend timing: mark navigation start and the frame after the last page renders
  (`performance.mark`), read through the Tauri WebDriver or a debug command.
- Memory: the app process plus its WebView helper processes; report both.
- Use `fm-cli fixture` for the trees; add a `trash-batch` fixture if needed.

## Agent Notes
- Numbers from competitors are self-reported on their own hardware; compare like with like on
  one machine before claiming anything.
- 2026-12-30 claude: http-host part done: `scripts/benchmark-host.mjs`, `docs/benchmarks.md`, worst
  gap filed as 0563. It found that name search returned nothing in folders Spotlight does not cover
  (fixed in `fm-search`). Open: packaged desktop timings and memory, Finder/Explorer by hand, trash,
  the README link is there but the CI regression job is not.
  The search fix covers an empty index answer only: a folder Spotlight covers in part can still
  miss files.
- 2026-12-31 claude: status kept in_progress. Harness and end-to-end timings landed in `f27c3a85` (bench). Published comparison against Finder and Explorer not yet done.
