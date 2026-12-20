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

## Agent Notes
- 2026-12-20 claude: drafted from the SFTP review. If `russh-sftp` 2.x cannot pipeline (the workspace
  pins 2.x because 3.x breaks against russh 0.65), implement the read/write requests on its raw
  protocol layer or upgrade both together.
