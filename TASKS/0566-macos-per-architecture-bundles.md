# 0566 Separate macOS bundles for Apple Silicon and Intel

Status: in_progress
Priority: medium
Subsystem: release
Depends on: none

## Context
The universal dmg is 156 MB and installs as 421 MB because it holds both architectures. User decision: ship one bundle per architecture.

## Acceptance Criteria
- A release publishes an Apple Silicon and an Intel dmg and updater archive, each signed and notarized.
- The updater manifest's `darwin-aarch64` and `darwin-x86_64` entries point at their own bundle; an installed universal build updates to the right one (tested).
- Promotion updates the Homebrew cask with both (`on_arm` / `on_intel`).
- Release notes say which download is for which Mac.
- Record the real sizes before and after (includes the symbol stripping and source map removal already made).

## Implementation Notes
- `.github/workflows/release-desktop.yml` (`MACOS_TARGET`, `build:tauri --target universal-apple-darwin`): two jobs, can run in parallel.
- `scripts/generate-updater-manifest.mjs` (expects exactly one `.app.tar.gz`) and its test; asset names must differ per architecture.
- `.github/workflows/promote-desktop-release.yml` (dmg checks, cask).
- `--features semantic-gemma` is passed to the universal build today; check it for each target.

## Agent Notes
- 2027-01-01: Written from a design interview with the user; decisions above are agreed. Not started.
- 2027-01-01: Split implemented: matrix job in `release-desktop.yml` (updater tarball renamed `Procyon_<version>_<aarch64|x64>.app.tar.gz`), `generate-updater-manifest.mjs`, cask `--intel-asset` in `generate-package-manager-files.mjs` and `publish-homebrew.yml`, README. Single universal releases (e.g. v0.8.0-19) stay promotable by design. Script tests 255/255.
- Sizes, Apple Silicon, local unsigned build with symbol stripping and no source maps: dmg 65 MiB (universal 0.8.0-19: 156), app 157 MiB (installed universal: 421 MB).
- Still open, needs a release: both signed and notarized builds (Intel never built alone), asset names on the release, and an installed universal build updating to its architecture's bundle. Then mark done.
- 2027-01-01: Code review fixes: tags without the split are refused by the release workflow (promote them instead); the Homebrew workflow fails rather than publish a cask without the Intel dmg. Known edge: a universal install forced to run under Rosetta updates to the Intel bundle and stays there (no semantic search). `site/index.html` still offers the v0.3.1 universal DMG (pinned link, works).
- Before tagging: `Cargo.toml` changed, so the Gemma candidate needs re-signing after the push.
