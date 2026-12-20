# 0504 SFTP throughput: pipelined requests and parallel channels

Status: open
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
