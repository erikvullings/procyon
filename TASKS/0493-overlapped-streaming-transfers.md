# 0493 Overlap reading and writing in streamed transfers

Status: open
Priority: high
Subsystem: backend, operations, remote
Depends on: none

## Context
`copy_item.rs` streams with one 128 KiB buffer: read, then write, then read again. For any remote
side the two latencies add up instead of overlapping: SFTP → local, local → OneDrive, SFTP → FTP
all wait for one side while the other is idle. At 30 ms round trip and one 128 KiB block per round
trip, that is about 4 MB/s regardless of bandwidth. The buffer size is fixed for every pair.

## Acceptance Criteria
- A pipelined copy: a reader task fills a bounded queue of buffers (e.g. 4–8 × 1 MiB, adaptive to
  the measured rate) and a writer task drains it. Cancellation, pause, progress, resume offsets and
  the "drop the writer on error" rule stay as they are.
- Buffer size and depth come from both providers' `TransferCapabilities` (a new
  `preferred_chunk`/`max_in_flight` hint), with defaults for local, SFTP, FTP, WebDAV, S3 and
  OneDrive.
- Memory per transfer stays bounded and is documented; 0443's parallel small files multiply it, so
  a global budget caps the sum.
- Benchmark (0440): local ↔ SFTP at 0, 30 and 100 ms added latency (`tc netem` in CI on Linux),
  local → S3 fixture, before and after; target ≥ 3× at 30 ms.

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete review. SFTP itself also needs pipelined
  requests (0504); this task overlaps the two sides, 0504 fills the SFTP side.
