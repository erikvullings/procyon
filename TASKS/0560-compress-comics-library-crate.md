# 0560 Extract a library crate from compress_comics

Status: done
Priority: medium
Subsystem: backend
Depends on: none

## Context
Procyon should offer comic compression as a first-party feature: a context-menu action on CBR/CBZ
files and on folders containing comics, with a dialog for max compression, overwrite vs copies and
similar options (saved on change). Plugins cannot do this (ADR 0006 gives no filesystem access;
file mutation must go through the operation engine), so the compressor must be usable as a Rust
library. Source: https://github.com/erikvullings/compress_comics (MIT, v1.1.1, Rust).

Today `compress_comics` is binary-only: `src/main.rs` (1519 lines), no `lib.rs`. CLI parsing (clap),
progress output (indicatif) and processing logic are mixed in one file.

## Acceptance Criteria
- The compressor lives in a library crate with no clap, indicatif or stdout printing.
- The library exposes a typed API: input path, options (quality, target height, overwrite vs copy,
  output naming), a progress callback, a cancellation signal, and a result report per file.
- Errors are `thiserror` types in the library; `anyhow` only in the CLI binary.
- The CLI is a thin wrapper over the library and keeps its current flags and behaviour.
- Library tests cover CBZ and CBR input, folder globbing, and the overwrite/copy naming rules.
- Pre-release check: `cargo clippy --all-targets -- -D warnings` and tests pass on macOS and Windows
  (paths must not be hard-coded Unix paths).
- Optional: PDF and EPUB support behind cargo features, so Procyon can skip lopdf/epub/jpeg2k.

## Implementation Notes
- Work in the `compress_comics` repository, not in Procyon. Procyon then depends on it by git or
  crates.io version, or vendors it under `crates/`. Decide with the user before vendoring.
- Output is written as ZIP data with a `.cbr` extension (`ZipWriter`), not real RAR. Keep this
  unless the user decides otherwise; document it in the library API.
- Originals are replaced via a temp file named `<stem>_temp_compressed.cbr`, then renamed. Copies
  are named `<stem> optimized_webp_q<N>.cbr`. Move this policy into the library, not the CLI.
- RAR input uses `unrar` (read-only). Input falls back to ZIP when RAR extraction fails.
- Heavy deps to consider behind features: `lopdf`, `epub`, `jpeg2k`, `hayro-jbig2`, `moxcms`.

## Agent Notes
- Investigation (2026-12-28): repo metadata via `gh`; `src/` is `main.rs` only. No prior work done.
- Next step: open the separate project and extract the library per the Acceptance Criteria.
- 2026-12-29 claude: already done in the external repo, verified rather than redone. `compress_comics`
  commit `f4d7896` (release 1.2.0, 2026-12-28) split out the library; `c908813` and `48974c3`
  followed (1.2.1). Checked against the criteria:
  - No clap, indicatif or printing in the library: they sit behind the `cli` feature; `println!`
    only in the doc example and `src/main.rs`.
  - `compress(path, &Options, progress, &cancel) -> Report`, `thiserror` `Error`; `anyhow` only in
    the CLI.
  - Tests in `tests/compress.rs` (17): CBZ and CBR input, folder and glob discovery, copy and
    overwrite naming, backups, dry run and cancel.
  - `cargo clippy --all-targets -- -D warnings` clean; `cargo check --lib --no-default-features`
    builds; `cargo test --no-default-features` passes (macOS).
  - Windows: the release workflow runs the tests on `windows-latest` before building; not run here.
  - Optional PDF, EPUB and JPEG 2000 features: present.
  - Not done here: Procyon integration (a later task) and vendoring, which still needs a decision.
