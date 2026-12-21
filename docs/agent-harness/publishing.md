# Publishing the Sendril crates

Nothing here has been run. Publishing is public and permanent: a published version can be yanked, but
the name and the version number are never freed. Do these steps yourself.

Names: `sendril-agent`, `sendril-llm`, `sendril-mcp` (libraries) and `sendril` (the CLI; a placeholder
release lives in `packaging/sendril/`, outside the Procyon workspace). The name was cleared by hand in
TMview for Nice classes 9 and 42; that is not a legal opinion.

## Before the first publish

1. Account: a crates.io account linked to GitHub with a verified email. Create an API token with the
   scopes `publish-new` and `publish-update`, limited to the crate names above if you can; run
   `cargo login` (the token goes to `~/.cargo/credentials.toml`, never into a repository or a chat).
2. Optional: enable two-factor authentication on the GitHub account behind it.
3. Pick the owners: after the first publish, `cargo owner --add github:<org>:<team>` adds a team so the
   crates do not hang on one person.
4. Decide the first versions. Libraries: `0.1.0` (or `0.1.0-alpha.1`, which `^0.1` ignores, if you want
   a rehearsal). Placeholder CLI: `0.0.1`, so the real CLI can start at `0.1.0`.
5. Check the names are still free: `cargo search sendril` and `cargo search sendril-agent` print
   nothing.

## Checks per library crate

Run from the repository root, with the pinned toolchain (`PATH="$HOME/.cargo/bin:$PATH"`).

```bash
node scripts/check-standalone-agent.mjs      # the three crates alone, with crates.io deps only
cargo package -p sendril-agent --list        # what ships: no fixtures, no secrets, README and LICENSE in
cargo publish -p sendril-agent --dry-run
```

Then the same for `sendril-llm` and `sendril-mcp`. A dry run of the dependents fails until
`sendril-agent` is on the index, because their `version = "0.1"` dependency must resolve; that is
expected, so dry-run them after publishing `sendril-agent`.

Each manifest needs: `description`, `license`, `repository`, `readme`, `keywords` (at most 5),
`categories`, `rust-version`, a `version` on every path dependency, and no `publish = false`.
Each crate needs its own `LICENSE` file in the package (copy the repository one) and a `CHANGELOG.md`.

## Order

1. `cargo publish -p sendril-agent`; wait until `cargo search sendril-agent` shows it (a minute or two).
2. `cargo publish -p sendril-llm` and `cargo publish -p sendril-mcp` (either order).
3. `sendril-agent` `0.1.2` first (it adds `os_sandbox` and `compact_turn`, which the CLI needs), then the CLI `sendril` `0.1.0`: `cd packaging/sendril && cargo publish --dry-run && cargo publish` (its dry run resolves `sendril-agent = "0.1.2"` from the index, so run it after the library is live).
4. Tag the repository (`sendril-agent-v0.1.0`, ...) and push the tags.

## Afterwards

- Check docs.rs built all three (a failed build shows on the crate page).
- `cargo install sendril` prints the placeholder notice.
- Add the crates.io badges to the READMEs; point `docs/agent-harness/README.md` at them.
- Remember that each later release needs a version bump in the crate's own `Cargo.toml` (the workspace
  version no longer drives these crates), a CHANGELOG entry, and a bump of the `version = "0.x"` pin in
  its dependents when the change is breaking (a minor bump under 0.x).
- Replace the placeholder with the real CLI soon; crates.io treats names held without use as
  squatting. The CLI is ready as `0.1.0` (`packaging/sendril`, task 0543; sandbox on by default, signed
  off 2026-12-21, history compaction): publish `sendril-agent` `0.1.2` first, then the CLI.

## If something goes wrong

- A bad release: `cargo yank --version 0.1.0 sendril-agent` stops new dependents; it does not delete.
  Fix and publish `0.1.1`.
- A leaked token: revoke it at crates.io, then create a new one.
- A trademark or name complaint: reply through crates.io support; keep the clearance notes above.
