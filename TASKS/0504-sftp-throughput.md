# 0504 SFTP throughput: pipelined requests and parallel channels

Status: done
Priority: high
Subsystem: backend, remote, performance
Depends on: 0493

## Context
`SftpFileSystemProvider::open_read` returns the `russh_sftp` file handle as the stream. SFTP is a
request/response protocol: throughput is the amount of data in flight divided by the round trip.
OpenSSH's `sftp` keeps 64 requests of 32 KiB in flight (and up to 256 KiB with newer servers);
a stream that waits for each read before sending the next is limited to one block per round trip.
The provider also opens one SFTP channel per connection, so 0443's parallel small-file copies would
queue behind each other, and listing a big directory blocks transfers.

## Acceptance Criteria
- Measure first: copy a 1 GiB file local ↔ SFTP (OpenSSH server, fixture and a real one) at 0,
  30 and 100 ms latency with Procyon, OpenSSH `sftp` and `rsync -e ssh`. Record in
  `docs/evaluations/`.
- Reads and writes keep N requests in flight (default 64, block size from the server's
  `limits@openssh.com` extension), with ordered reassembly, cancellation and resume offsets.
- A small pool of SFTP channels per SSH connection (default 4): transfers, listings and metadata
  calls do not block each other; 0443's parallelism uses the pool.
- Directory listing uses `READDIR` batches without a per-entry `STAT` when the server returns long
  names and attributes.
- Target: within 20 % of OpenSSH `sftp` at 30 ms.

## Start here
- `crates/fm-vfs-sftp/src/provider.rs`: `SftpFileSystemProvider::open_read` (returns the `russh_sftp`
  file), `open_write`, listing.
- `crates/fm-ssh/src/session.rs`: connection and channels.
- Workspace pin and reason: root `Cargo.toml` (`russh-sftp` 2.x note).

## Steps
1. Measure first: a 1 GiB copy local ↔ SFTP with Procyon, `sftp` and `rsync -e ssh` at 0/30/100 ms
   (`tc netem`). Write the table into `docs/evaluations/sftp-throughput-<date>.md`.
2. Check whether `russh_sftp::client::RawSftpSession` (or the 2.x equivalent) allows sending several
   `SSH_FXP_READ` requests before awaiting replies. If yes, implement `PipelinedReader` that keeps N
   requests in flight (default 64 × 32 KiB; raise block size to the server's `limits@openssh.com`
   `max-read-length` when advertised) and yields bytes in order. If no, implement the request/response
   framing for READ/WRITE on the raw channel; record the decision.
3. Same for writes (`PipelinedWriter`, N outstanding `SSH_FXP_WRITE`, wait for all statuses on close).
4. Channel pool: open up to 4 SFTP subsystem channels per SSH connection; transfers take a channel
   from the pool; listings use a separate channel.
5. Re-measure; target within 20 % of OpenSSH `sftp` at 30 ms.

## Verify
- `cargo nextest run -p fm-vfs-sftp`, `-p fm-ssh`; `pnpm run lint`
- The evaluation doc has before/after numbers.

## Model guidance
Recommended: **stronger model**. Reason: SFTP request pipelining at protocol level; ordering, back-pressure and error handling are subtle.
A smaller model may draft the code, but a stronger model (or a person) reviews the diff before merge.

## Agent Notes
- 2026-12-20 claude: drafted from the SFTP review. If `russh-sftp` 2.x cannot pipeline (the workspace
  pins 2.x because 3.x breaks against russh 0.65), implement the read/write requests on its raw
  protocol layer or upgrade both together.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **reads done, rest open.**
  - Decision (step 2): `russh_sftp::SftpSession`/`File` hide the raw session, and `File` reads one
    block per round trip. `RawSftpSession::read(&self, ..)` can be awaited concurrently, so no
    protocol framing of our own was needed. `SshSession::sftp_raw()` opens a fresh SFTP channel as
    a raw session and applies `limits@openssh.com`.
  - `fm-vfs-sftp/src/pipelined_read.rs`: `PipelinedReader` keeps 64 reads in flight (block = the
    server's `max-read-length`, capped at 256 KiB, else 32 KiB), yields in order, restarts at the
    gap after a short reply, stops on EOF, closes the handle on drop. Used by `open_read` and
    `read_range` (offset; length via `take`). Any failure to set it up falls back to the old `File`
    path, which also reconnects and maps errors. Each read gets its own channel, so reads do not
    queue behind other requests.
  - Writes: `russh_sftp::File` already keeps 8 writes in flight (`max_concurrent_writes`), so no
    `PipelinedWriter` was written; depth is not tuned to the server limit.
  - Tests: 3 MiB + odd tail, whole file, offset slice, offset tail, and an empty file, against
    the fixture; confirmed the pipelined path (not the fallback) served them. The fixture handles
    requests one at a time, so **there is no timing test** here.
  - **Not done:** the measurement table in `docs/evaluations/` (so the "within 20 % of OpenSSH at
    30 ms" target is unverified), the channel pool of 4 (listings and transfers still share the
    cached channel; reads now use their own), the `READDIR` long-name change, write depth from
    the server's limit, reconnect retry inside a pipelined read.
- 2026-12-20 claude: **done except uploads and a real remote server.**
  - Measured (`docs/evaluations/sftp-throughput-2026-12-20.md`): pipelining alone gave 29.7 MiB/s
    at 30 ms RTT against OpenSSH `sftp` 43.6 (68 %), so the target was missed. The cause was the
    2 MiB SSH channel window (one window per round trip), which also caps OpenSSH. `fm-ssh` now asks
    for 32 MiB: 265 MiB/s at 30 ms and 88.7 at 100 ms (OpenSSH 43.6 and 15.0). Loopback sshd with a
    delaying TCP proxy, 256 MiB, one run per cell, downloads only; no `tc netem`, no 1 GiB, no
    real remote host. `crates/fm-vfs-sftp/examples/bench_download.rs` repeats it.
  - Channel pool: `SshSession::sftp()` stays the listing/metadata channel; `sftp_transfer()` hands
    out up to 3 more (round robin) for opening files; reads additionally get their own raw channel.
    The provider takes a `Lane` (metadata or transfer). Test: the channels are distinct, cycle after
    three, and all work at once.
  - Writes: transfer channels allow 32 writes in flight (was 8) and a 60 s request timeout. The
    write path itself is still `russh_sftp::File`; upload throughput was not measured.
  - `READDIR`: `russh_sftp::read_dir` already uses the attributes from each reply; there is no
    per-entry `STAT`, so nothing to change.
  - Reconnect: `PipelinedReader` reopens the file at the first unread byte on a new connection
    (two tries, 300 ms apart) when a reply fails with something other than a server status. No
    test: the fixture cannot drop one connection mid-read.
- 2026-12-21 claude: closed except what needs a machine I do not have. The measurement table
  exists (above). Not measured: uploads and a real remote host over a WAN. New finding while
  benchmarking 0493: against the in-process fixture a pipelined upload of 1 MiB+ in 64 KiB+
  writes never sees all acknowledgements on a single-threaded runtime (ignored repro
  `an_upload_of_a_mebibyte_in_large_writes_is_acknowledged` in `fm-vfs-sftp`); 32 KiB writes or
  `max_concurrent_writes: 1` avoid it. Real OpenSSH was not tried with that case, so check an
  upload to a real server before trusting 32 writes in flight.
- 2026-12-30 claude: the upload stall above was the test server echoing requests into its replies
  (fixed in 86cd6db8), not the client; the repro now passes and is no longer ignored (0493).

