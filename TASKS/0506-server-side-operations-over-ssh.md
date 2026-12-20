# 0506 Server-side operations over SSH

Status: in-progress
Priority: medium
Subsystem: backend, remote, operations
Depends on: 0504

## Context
On an SSH connection Procyon moves every byte through the client: copying a folder on the same
server downloads and re-uploads it (`SERVER_SIDE_COPY` is off because "no portable SFTPv3
primitive exists"), a checksum downloads the file, extracting a `.tar.gz` on the server downloads
the archive and uploads its contents, and searching a remote tree lists every directory. An SSH
connection can run commands, and OpenSSH ≥ 9.0 has the `copy-data` SFTP extension.

## Acceptance Criteria
- Per connection, "allow server-side commands" (off by default; on shows which commands Procyon may
  run). Commands are built from fixed templates with strict argument quoting, never from user text,
  and run with a timeout and cancellation (channel close).
- Same-server copy: SFTP `copy-data` when advertised; else `cp -a -- SRC DST` (or `cp -R -p` on
  BSD/macOS after `uname` detection). Progress by polling the destination size. Falls back to
  streaming when neither works.
- Checksums: `sha256sum`/`shasum -a 256`/`b3sum` (0495).
- Extract/create archives on the server: `tar`, `unzip`/`zip`, `7z` if present; shown as normal
  operations with the same conflict choices (target folder must be new or empty, else ask).
- Search on the server with `find` (names) and `grep -rl` (content) where available, streamed
  into the search results; listing fallback otherwise.
- Disk usage with `du`.
- Each server-side path has a fixture test against the `fm-ssh` test server, and a fallback test
  when the command is missing.

## Start here
- `crates/fm-ssh/src/session.rs` (open exec channels), `crates/fm-vfs-sftp/src/provider.rs`
  (`SERVER_SIDE_COPY` off, checksum by transfer).
- Connection settings: `crates/fm-connections/src/configuration.rs`.

## Steps
1. Add `allow_server_commands: bool` (default false) to the SSH configuration and the editor, with the
   list of commands Procyon may run shown next to it.
2. Create `crates/fm-vfs-sftp/src/remote_exec.rs` with `fn shell_quote(&str) -> String` (POSIX single
   quotes, `'\''` escaping) and `async fn run(template: RemoteCommand, args) -> Output` where
   `RemoteCommand` is an enum of fixed templates: `Uname`, `CopyGnu{src,dst}` (`cp -a -- SRC DST`),
   `CopyBsd{src,dst}` (`cp -Rp -- SRC DST`), `Sha256{path}` (`sha256sum -- P` or `shasum -a 256 -- P`),
   `TarExtract{archive,dst}`, `Unzip{archive,dst}`, `FindName{root,pattern}`, `GrepFiles{root,pattern}`,
   `Du{root,depth}`. No free-form commands. Unit-test quoting with hostile names (spaces, quotes,
   newlines, leading dashes).
3. Same-server copy: if the SFTP server advertises `copy-data`, use it; else if commands allowed, run
   `Uname` once per connection to pick GNU vs BSD `cp`, then copy; progress by polling destination size
   every second; on any error fall back to streaming.
4. Checksums via `Sha256` (feeds 0495's `native_hash`).
5. Extract on server: target folder must not exist or be empty; otherwise ask (reuse conflict dialog).
6. Search: `FindName`/`GrepFiles` streamed line by line into search results (0523's remote search).
7. Disk usage: `Du` (0516).

## Verify
- Fixture server tests for each command and for fallback when the command is missing.
- `cargo nextest run -p fm-vfs-sftp`; `pnpm api:check`; `pnpm run lint`

## Model guidance
Recommended: **stronger model + human review**. Reason: builds shell commands from file names; quoting mistakes are command injection.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge, and a person signs off in Agent Notes before release.

## Agent Notes
- 2026-12-20 claude: drafted from the remote-operations review.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-21 claude: **command templates and quoting done; nothing runs yet.** Status in-progress.
  - `fm-vfs-sftp::remote_exec`: `shell_quote` (POSIX single quotes), `RemoteCommand` (Uname, Copy,
    Sha256, TarExtract, Unzip, FindName, GrepFiles, Du: fixed templates, `--` before every path, a
    relative `find` root anchored with `./`), `ToolFlavour::from_uname`, `parse_sha256`.
  - Tests include a real `sh` reading hostile names back byte for byte (spaces, quotes, a leading
    dash, newline, `; touch pwned #`, `$(...)`, backticks, globs) and a check that no command in a
    name runs. **Needs the human sign-off the task asks for before it is used.**
  - **Not done:** `allow_server_commands` in the SSH configuration, DTO and editor; running a
    command on an exec channel with timeout and cancellation (`fm-ssh` has no exec-and-collect, and
    its fixture only records the exec request); `copy-data`; same-server copy, server checksums
    (0495 `native_hash`), archives, `find`/`grep` search, `du`; fixture tests with a missing command.
