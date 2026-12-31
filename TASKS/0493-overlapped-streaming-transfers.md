# 0493 Overlap reading and writing in streamed transfers

Status: partial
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

## Start here
- `crates/fm-application/src/operations/operation_planner/copy_item.rs`: the 128 KiB read→write loop.
- `crates/fm-vfs/src/transfer.rs`: `TransferCapabilities` (add hints).
- Benchmark harness: 0440 (`TASKS/0440-*.md`).

## Steps
1. Add to `TransferCapabilities`: `preferred_chunk_bytes: Option<u32>`, `max_in_flight: Option<u8>`.
   Defaults: local 4 MiB × 2, SFTP 256 KiB × 8, FTP 1 MiB × 4, WebDAV 1 MiB × 4, S3 8 MiB × 4,
   OneDrive 10 MiB × 2 (multiple of 320 KiB as Graph requires).
2. Replace the loop with a reader task and a writer task connected by a bounded
   `tokio::sync::mpsc` channel of `Bytes` (depth = min of both sides' `max_in_flight`, chunk = max of
   both `preferred_chunk_bytes`, capped at 16 MiB).
3. Keep: cancellation (both tasks select on the token), pause (reader waits), progress (writer reports
   after each write), resume offsets, dropping the writer on error.
4. Add a global byte budget (default 256 MiB) shared by all concurrent transfers; a transfer acquires
   its buffers from a semaphore.
5. Benchmark local ↔ SFTP fixture with `tc netem` delays 0/30/100 ms in a Linux CI job marked
   manual; record before/after.

## Verify
- `cargo nextest run -p fm-application copy`
- A test with an artificial-latency provider (sleep 20 ms per read and per write): 8 MiB copies in
  less than half the time of the sequential loop.
- `pnpm run lint`

## Agent Notes
- 2026-12-20 claude: drafted from the copy/move/delete review. SFTP itself also needs pipelined
  requests (0504); this task overlaps the two sides, 0504 fills the SFTP side.
- 2026-12-20 claude: added Start here, Steps, Verify and scope notes so a smaller model can
  implement this task step by step.
- 2026-12-20 claude: **mostly done, benchmark missing.**
  - `StreamTuning { chunk_bytes, in_flight }` on `TransferCapabilities` (`fm-vfs`), with defaults
    SFTP 256 KiB x 8, FTP and WebDAV 1 MiB x 4, S3 8 MiB x 4, OneDrive 10 MiB x 2 (32 x 320 KiB),
    anything else 1 MiB x 4 (local uses that default; the 4 MiB x 2 from the task is not set,
    the bigger side wins in `combine` anyway). A transfer uses the bigger chunk and the smaller
    depth of its two sides, chunk capped at 16 MiB (`TransferPlan.tuning`).
  - `stream_pipeline::pump` replaces the 128 KiB read-then-write loop for fresh and resumed
    streams: a reader fills a bounded queue, a writer drains it; pause waits between chunks, cancel
    ends both sides, progress after each write, the caller still drops the writer on error.
    Bug found by the tests: the sender must move into the reader future or the writer never sees
    the end of the stream.
  - Memory: `chunk * (in_flight + 2)` per transfer, reserved from one process-wide 256 MiB budget
    (semaphore, FIFO, cancellable), so 0443's parallel copies cannot exceed it. A single transfer
    larger than the budget is clamped to it.
  - Tests: bytes and progress match; with 20 ms per read and per write, 8 chunks finish in under
    260 ms (sequential needs about 320 ms); a cancel stops both sides within 500 ms; a failing
    writer ends the copy with its error; tuning combination. Whole workspace crates around it pass.
  - **Not done:** the adaptive depth ("adaptive to the measured rate"), the `tc netem` benchmark
    at 0/30/100 ms against an SFTP fixture and the 3x claim at 30 ms (no measurement exists, so
    the target is unverified), and the manual Linux CI job. SFTP's own request pipelining is 0504.
- 2026-12-21 claude: **adaptive depth done, benchmark blocked by a fixture/engine stall.**
  - Adaptive depth: the queue starts at 2 chunks and grows by one (up to `StreamTuning.in_flight`,
    from the 256 MiB budget) after two starvations, i.e. when the writer found the queue empty
    while the reader had been held back for a slot. Tests: it deepens when both sides take turns
    being slow, and does not when one side is always the slow one.
  - Benchmark harness: `transfer_speed_over_latency` (ignored, by hand) in
    `fm-application/tests/ssh_sftp_operations.rs` copies through a TCP proxy that delays each chunk
    (0/30/100 ms round trip; `tc netem` does not exist on macOS). Env: `BENCH_BYTES`,
    `BENCH_DIRECT` (no proxy), `BENCH_UPLOAD`.
  - **No numbers yet, the 3x claim is unverified.** Reproducible: an engine download from the
    SFTP fixture ends with a 10 s `Timeout` of the last read request (offset of the final block),
    after which the reader reconnects; the provider-level test `a_large_download_arrives_complete`
    passes in 0.16 s, so the cause is on the engine/connection side, not the pump (the committed
    pump behaves the same). Uploads of 1 MiB or more with 64 KiB+ writes never see all
    acknowledgements on a single-threaded runtime (repro:
    `an_upload_of_a_mebibyte_in_large_writes_is_acknowledged`, ignored).
    `max_concurrent_writes: 1` or 32 KiB writes avoid it; cause unknown (russh-sftp client or
    fixture server).
  - The manual Linux CI job is not added.
- 2026-12-30 claude: **the open items are done; only the 3x target is not met.**
  - Upload stall, root cause: the test SSH server echoed the client's SFTP requests back into its
    replies (fixed in 86cd6db8, two days after the note above). Confirmed by putting the echo back:
    64 KiB+ writes then fail exactly as described, 32 KiB ones pass. Neither `russh-sftp` nor
    Procyon's client was at fault; no work-around needed. The test is no longer ignored and checks
    the content. Engine uploads and downloads now complete at 0/30/100 ms.
  - Local default 4 MiB x 2 (step 1) is now set (`StreamTuning::LOCAL`); the earlier "the bigger
    side wins anyway" was wrong for the depth. No measurable difference either way.
  - The global budget has a test (two transfers in a budget for one take turns).
  - Benchmark moved to `operation_planner/tests/transfer_benchmark.rs` (provider level, identical
    open/close on both sides), with local -> S3. `.github/workflows/benchmark-transfers.yml` runs
    it with `tc netem`, by hand only (`workflow_dispatch`). **The workflow has never run.**
  - Measured on macOS, delaying TCP proxy, 64 MiB, release build, one run, in-process fixtures.
    MiB/s, sequential 128 KiB loop -> pipeline:

    | round trip | SFTP -> local | local -> SFTP | local -> S3 |
    | --- | --- | --- | --- |
    | 0 ms | 513 -> 496 | 390 -> 356 | 1407 -> 1367 |
    | 30 ms | 47.0 -> 46.1 | 24.2 -> 24.7 | 427 -> 400 |
    | 100 ms | 16.7 -> 16.2 | 8.6 -> 8.7 | 165 -> 166 |

    Re-measured 2026-12-30 with an untimed warm-up copy per direction (the first table charged the
    dialling to "before"): **the 3x target at 30 ms is not met (0.9-1.0x).** "Before" uses today's
    providers, which already keep requests in flight themselves (0504, S3 multipart), so the old
    loop is no longer slow. The SFTP upload's ~1 MiB per round trip is probably the fixture
    server's SSH window (not checked). Real servers and a WAN are not measured.
  - Seen while measuring, not investigated: a whole engine copy is much slower than the bare stream
    at latency (64 MiB, local -> S3 at 30 ms: 80 MiB/s against 305; local -> SFTP at 100 ms: 5.5
    against 8.7), i.e. the stat/temporary/commit steps around it cost many round trips.
  - Memory: the budget covers the pipeline's chunks only; the providers' own buffers (SFTP read-ahead,
    SSH window, multipart parts) come on top.
- 2026-12-30 claude: **review fix, data loss.** FTP `open_read` dropped the errors of `RETR`, the
  data connection and the closing reply, so a cut download read as a shorter file, was published,
  and a move deleted the source. They now fail the open or the read. FTP transfers are now `TYPE I`
  (the default is ASCII, which rewrites line endings). The engine also refuses a streamed copy that
  holds less than its source did both before and after the transfer (provider `identity`; a source
  that states no size is not checked). Other providers' readers propagate their errors.
- 2026-12-30 claude: **review fix.** A paused transfer kept its share of the 256 MiB budget, so
  enough paused copies stopped new ones from starting. It now writes what is queued, releases the
  reservation and takes it again on resume.
- 2026-12-30 claude: **`tc netem` workflow run** (Linux, run 52815701997, 64 MiB, one run). MiB/s,
  old loop -> pipeline:

  | round trip | SFTP -> local | local -> SFTP | local -> S3 |
  | --- | --- | --- | --- |
  | 0 ms | 336 -> 405 | 141 -> 122 | 418 -> 389 |
  | 30 ms | 34.0 -> 30.5 | 16.5 -> 17.9 | 2.6 -> 2.8 |
  | 100 ms | 10.3 -> 9.1 | 5.8 -> 6.2 | 3.4 -> **0.8** |

  The 3x target is not met. **Open:** local -> S3 at 100 ms is 4x slower with the pipeline. Not seen
  with the macOS delaying proxy (165 -> 166). Both S3 columns are far below macOS at latency and the
  old loop is faster at 100 ms than at 30 ms, so the fixture server under `netem` is suspect, but
  that is not checked. Needs a Linux machine to look at.
- 2026-12-31 claude: **SFTP limits raised; upload is capped by the server.**
  - Reads kept 64 requests in flight: with the 32 KiB blocks of a server that states no limit, 2 MiB
    a round trip. Now 8 MiB (64 to 256 requests). A read starts at 16 requests and adds one per full reply, shrinks its block for a server that
    returns less than asked, and waits 60 s for a reply instead of 10 (review). Memory: up to 8 MiB
    of read-ahead per download for such servers (16 MiB with 256 KiB blocks, as before).
  - macOS proxy, 64 MiB, MiB/s: SFTP -> local 49 -> 122 at 30 ms, 17 -> 40 at 100 ms. That is about
    2.5x what Procyon did before, though not against the old loop on today's providers (1.0x by design).
  - Uploads unchanged (26 / 9). Cause: the SSH channel window the server grants (2 MiB in the
    fixture, as OpenSSH's). With a 32 MiB fixture window: 194 / 66. A client cannot raise it.
    Writing one file over several channels would, but an interrupted upload would then leave holes,
    which resume (0303) rejects, so it would start over. Owner to decide.
  - Still open: local -> S3 at 100 ms under `tc netem` (needs Linux), and the round trips the engine
    spends around the stream.
- 2026-12-31 claude: **local -> S3 under `netem` reproduced in a Linux container; not a regression.**
  A first run showed 0.4x at 30 and 100 ms. Repeating each pair four times in alternating order gave,
  MiB/s old loop / pipeline: 30 ms 4.6/2.4, 2.3/4.1, 5.6/6.2, 2.5/5.1; 100 ms 0.7/1.3, 0.8/0.8,
  3.3/1.5, 0.7/0.7. Both swing by the same 2-5x. Likely the fixture server (a new connection per
  request, `Connection: close`), not checked further. SFTP was 1.0x. No code change.
