# 0506 Server-side operations over SSH

Status: done (archives and pause blocked, see notes)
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
- 2026-12-21 claude: **exec channel, `allow_server_commands`, same-server copy, SHA-256 and name search done.**
  - `fm-ssh`: `SshSession::exec` / `exec_stream` (`ExecLimits` timeout and output cap, cancellation
    through a token, dropping the stream closes the channel), `ExecOutput`, `ExecEvent`. The
    fixture can now really run commands (`run_commands`, `lack_command`, `refuse_commands`): `sh -c`
    in the fixture root, quoted absolute paths mapped to the real root and stripped from the output.
  - `allow_server_commands` (default off) in `SshConnectionConfiguration`, its DTO, the editor
    (tick box with the commands listed in the help text, 8 locales) and the generated API.
    `SshConnectionResolver::allows_server_commands` tells the provider; no command runs without it.
  - `fm-vfs-sftp::server_side`: `uname` once per connection (GNU or BSD tools, cached), then
    - `server_side_copy` (+ `_controlled`): `cp -a`/`cp -Rp` within one connection, destination size
      polled every second for progress; `Ok(false)` (streaming) when commands are off, the tool is
      missing or fails, and a partial copy is removed first. The capability is advertised on, so the
      planner asks; the answer is the fallback.
    - `native_hash` (SHA-256 via `sha256sum`/`shasum -a 256`): feeds 0495 (the verified copy no
      longer reads an SFTP destination back); `native_hash_algorithms` is SHA-256.
    - `search_names`: `find -iname '*q*'` with glob characters escaped, capped at 5000 results; the
      search engine (0523) uses it and still filters by name.
  - Tests: fixture tests for each command, for commands off, and for each tool missing (falls
    back); hostile names stay inert; end-to-end copy within a server runs `cp` there, and streams
    when `cp` is missing; glob characters in a query are literal.
  - **Open:** SFTP `copy-data` extension (russh-sftp does not expose extended requests), archives
    on the server (`TarExtract`/`Unzip` templates exist, no operation uses them), `du` (0516),
    `grep -rl` content search, pausing a running server copy (it can only be cancelled). **Human
    sign-off of the command templates and quoting is still required before release.**
- 2026-12-22 claude: **copy-data, content search and du done.**
  - `SshSession::sftp_copy_data`: the OpenSSH `copy-data` request on a raw SFTP channel (used when
    the server advertises it; needs no command permission because it is SFTP, not a shell). The
    provider tries it first, remembers a server without it, then `cp` when commands are allowed,
    then streaming. Cancelling drops the channel. The fixture now answers `copy-data`
    (`withhold_copy_data` plays an older OpenSSH).
  - `FileSystemProvider::search_contents` (new, default none): SFTP runs `grep -rlF[i]`; a status 1
    is "no match" (empty page), 2+ is a failure. `fm-search` uses it for a plain-substring content
    query and then reads only the files it names (the regex query still walks). Test with the
    mock provider proves the walk does not happen; fixture test covers case, glob/quote characters
    in names and no-match.
  - `FileSystemProvider::folder_size` (new, default none): SFTP runs `du -k -d 0`; 0516 can call it
    for SFTP folders (its other steps are untouched).
  - **Blocked, with the reason:** (1) archive extraction on the server: Procyon has no extract
    operation at all (extracting is a copy out of the `archive://` provider), so there is no
    operation to run `tar`/`unzip` for, and no conflict dialog for "target folder must be new or
    empty"; the `TarExtract`/`Unzip` templates stay unused until an extract operation exists.
    (2) Pausing a server copy: `cp` and `copy-data` cannot be paused (OpenSSH ignores SSH
    signals); pause/cancel on such a copy only takes effect between files, cancel stops it.
